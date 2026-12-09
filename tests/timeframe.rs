// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 6b — `timeframe.*` namespace: period flags, `in_seconds`,
//! `from_seconds`, `change`, against the PYNE SoT
//! (`pynescript/ast/evaluator/builtins/timeframe.py` + `utility.py`).
//!
//! `Bar::time` is epoch **seconds**. `timeframe.change` resolves bare
//! `D`/`W`/`M` (and `1D`/`1W`/`1M`) on the UTC calendar (proleptic Gregorian,
//! ISO weeks); every other timeframe uses fixed-width buckets.

use pyne::eval::{
    eval_bars, eval_bars_full, eval_bars_full_with_timeframe, eval_bars_with_timeframe, Bar, Value,
};
use pyne::parser::parse;

// 2024-04-01 00:00:00 UTC (a Monday) == 1711929600.
const APR_01: i64 = 1_711_929_600;
// 2024-03-29 00:00:00 UTC (Friday, ISO week 13) == 1711670400.
const MAR_29: i64 = 1_711_670_400;
// 2024-03-31 00:00:00 UTC (Sunday, ISO week 13) == 1711843200.
const MAR_31: i64 = 1_711_843_200;
// 2024-04-02 / 03 / 05 / 30, 2024-05-01 / 02 (00:00 UTC).
const APR_02: i64 = 1_712_016_000;
const APR_03: i64 = 1_712_102_400;
const APR_05: i64 = 1_712_275_200;
const APR_08: i64 = 1_712_534_400;
const MAY_01: i64 = 1_714_521_600;
const MAY_02: i64 = 1_714_608_000;
// ISO week-year boundary: 2024-12-31 is ISO 2025-W01, 2025-01-01 also 2025-W01;
// 2023-12-31 is ISO 2023-W52.
const DEC_31_2024: i64 = 1_735_603_200;
const JAN_01_2025: i64 = 1_735_689_600;
const DEC_31_2023: i64 = 1_703_980_800;
const JAN_01_2024: i64 = 1_704_067_200;

fn bar_at(t: i64) -> Bar {
    Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, t)
}

fn bars_at(times: &[i64]) -> Vec<Bar> {
    times.iter().map(|&t| bar_at(t)).collect()
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars_at(&[APR_01]))
        .unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_tf(src: &str, timeframe: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_with_timeframe(&script, &bars_at(&[APR_01]), timeframe)
        .unwrap_or_else(|e| panic!("eval failed for {src:?} @{timeframe}: {e}"))
}

fn run_bars(src: &str, times: &[i64]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars_at(times)).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn err_bars(src: &str, times: &[i64]) -> pyne::eval::EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars_at(times)).unwrap_err()
}

fn bools(v: &[Value]) -> Vec<bool> {
    v.iter()
        .map(|v| match v {
            Value::Bool(b) => *b,
            other => panic!("expected bool, got {other:?}"),
        })
        .collect()
}

// ---------------------------------------------------------------- flags

#[test]
fn default_chart_timeframe_is_daily() {
    // eval_bars must keep the historical default ("D").
    assert_eq!(
        run("timeframe.period\n"),
        vec![Value::Str(std::rc::Rc::from("D"))]
    );
    assert_eq!(
        run("timeframe.main_period\n"),
        vec![Value::Str(std::rc::Rc::from("D"))]
    );
    assert_eq!(run("timeframe.multiplier\n"), vec![Value::Int(1)]);
    assert_eq!(run("timeframe.isdaily\n"), vec![Value::Bool(true)]);
    assert_eq!(run("timeframe.isdwm\n"), vec![Value::Bool(true)]);
    assert_eq!(run("timeframe.isintraday\n"), vec![Value::Bool(false)]);
    // eval_bars_with_timeframe with "D" matches the default.
    assert_eq!(run_tf("timeframe.period\n", "D"), run("timeframe.period\n"));
}

#[test]
fn flags_daily_and_aliases() {
    for tf in ["D", "1D", "DAY", "DAYS", "d", "day"] {
        assert_eq!(
            run_tf("timeframe.isdaily\n", tf),
            vec![Value::Bool(true)],
            "isdaily for {tf:?}"
        );
        assert_eq!(
            run_tf("timeframe.isdwm\n", tf),
            vec![Value::Bool(true)],
            "isdwm for {tf:?}"
        );
        assert_eq!(
            run_tf("timeframe.isintraday\n", tf),
            vec![Value::Bool(false)],
            "isintraday for {tf:?}"
        );
        assert_eq!(
            run_tf("timeframe.multiplier\n", tf),
            vec![Value::Int(1)],
            "multiplier for {tf:?}"
        );
    }
    // raw period string is preserved (PYNE keeps it as passed)
    assert_eq!(
        run_tf("timeframe.period\n", "DAY"),
        vec![Value::Str(std::rc::Rc::from("DAY"))]
    );
}

#[test]
fn flags_weekly_and_monthly() {
    for tf in ["W", "1W", "WEEK", "WEEKS", "w"] {
        assert_eq!(
            run_tf("timeframe.isweekly\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.ismonthly\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isdwm\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.multiplier\n", tf),
            vec![Value::Int(1)],
            "{tf}"
        );
    }
    for tf in ["M", "1M", "MO", "MONTH", "MONTHS", "m"] {
        assert_eq!(
            run_tf("timeframe.ismonthly\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isweekly\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.multiplier\n", tf),
            vec![Value::Int(1)],
            "{tf}"
        );
    }
    assert_eq!(run_tf("timeframe.multiplier\n", "6M"), vec![Value::Int(6)]);
    assert_eq!(
        run_tf("timeframe.ismonthly\n", "6M"),
        vec![Value::Bool(true)]
    );
    assert_eq!(
        run_tf("timeframe.multiplier\n", "12MO"),
        vec![Value::Int(12)]
    );
    assert_eq!(
        run_tf("timeframe.ismonthly\n", "12MO"),
        vec![Value::Bool(true)]
    );
    assert_eq!(run_tf("timeframe.multiplier\n", "3W"), vec![Value::Int(3)]);
    assert_eq!(
        run_tf("timeframe.isweekly\n", "3W"),
        vec![Value::Bool(true)]
    );
    assert_eq!(run_tf("timeframe.multiplier\n", "2D"), vec![Value::Int(2)]);
    assert_eq!(run_tf("timeframe.isdaily\n", "2D"), vec![Value::Bool(true)]);
}

#[test]
fn flags_minutes_and_hours() {
    // "1"/"15"/"59" are minute charts
    for tf in ["1", "15", "59"] {
        assert_eq!(
            run_tf("timeframe.isminutes\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.ishours\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isintraday\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isdwm\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
    }
    assert_eq!(run_tf("timeframe.multiplier\n", "15"), vec![Value::Int(15)]);
    // "60" and above are hourly (numeric periods >= 60 are hours)
    for tf in ["60", "120", "240", "1440", "1441"] {
        assert_eq!(
            run_tf("timeframe.ishours\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isminutes\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isintraday\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isdaily\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
    }
    assert_eq!(run_tf("timeframe.multiplier\n", "60"), vec![Value::Int(60)]);
    assert_eq!(
        run_tf("timeframe.multiplier\n", "240"),
        vec![Value::Int(240)]
    );
    // H suffix forms, case-insensitive
    for tf in ["1H", "4H", "4h"] {
        assert_eq!(
            run_tf("timeframe.ishours\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isintraday\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
    }
    assert_eq!(run_tf("timeframe.multiplier\n", "4H"), vec![Value::Int(4)]);
    assert_eq!(run_tf("timeframe.multiplier\n", "1H"), vec![Value::Int(1)]);
}

#[test]
fn flags_seconds() {
    for tf in ["1S", "30S", "0S"] {
        assert_eq!(
            run_tf("timeframe.isseconds\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isinseconds\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isintraday\n", tf),
            vec![Value::Bool(true)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isminutes\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
        assert_eq!(
            run_tf("timeframe.isdwm\n", tf),
            vec![Value::Bool(false)],
            "{tf}"
        );
    }
    assert_eq!(
        run_tf("timeframe.multiplier\n", "30S"),
        vec![Value::Int(30)]
    );
    // PYNE quirk: "0S" reports multiplier 1 (`int("0") or 1`)
    assert_eq!(run_tf("timeframe.multiplier\n", "0S"), vec![Value::Int(1)]);
    assert_eq!(
        run_tf("timeframe.isseconds\n", "D"),
        vec![Value::Bool(false)]
    );
    assert_eq!(
        run_tf("timeframe.isinseconds\n", "D"),
        vec![Value::Bool(false)]
    );
}

#[test]
fn flags_period_roundtrip_and_case_preservation() {
    assert_eq!(
        run_tf("timeframe.period\n", "4h"),
        vec![Value::Str(std::rc::Rc::from("4h"))]
    );
    assert_eq!(
        run_tf("timeframe.period\n", "  4H  "),
        vec![Value::Str(std::rc::Rc::from("4H"))]
    );
    assert_eq!(
        run_tf("timeframe.period\n", ""),
        vec![Value::Str(std::rc::Rc::from("D"))]
    );
    assert_eq!(
        run_tf("timeframe.period\n", "MONTH"),
        vec![Value::Str(std::rc::Rc::from("MONTH"))]
    );
    assert_eq!(
        run_tf("timeframe.main_period\n", "1M"),
        vec![Value::Str(std::rc::Rc::from("1M"))]
    );
}

// ------------------------------------------------------------ in_seconds

#[test]
fn in_seconds_table() {
    let cases = [
        ("1S", 1),
        ("30S", 30),
        ("1", 60),
        ("5", 300),
        ("15", 900),
        ("59", 3540),
        ("60", 3600),
        ("120", 7200),
        ("H", 3600),
        ("1H", 3600),
        ("4H", 14400),
        ("24H", 86400),
        ("D", 86400),
        ("1D", 86400),
        ("3D", 259200),
        ("W", 604800),
        ("1W", 604800),
        ("2W", 1209600),
        ("M", 2592000),
        ("1M", 2592000),
        ("6M", 15552000),
        ("12M", 31104000),
        ("MO", 2592000),
        ("3MO", 7776000),
        ("MONTH", 2592000),
        ("MONTHS", 2592000),
    ];
    for (tf, secs) in cases {
        let src = format!("timeframe.in_seconds(\"{tf}\")\n");
        assert_eq!(run(&src), vec![Value::Int(secs)], "in_seconds({tf:?})");
    }
}

#[test]
fn in_seconds_no_arg_defaults_to_chart_timeframe() {
    assert_eq!(run("timeframe.in_seconds()\n"), vec![Value::Int(86400)]);
    assert_eq!(
        run_tf("timeframe.in_seconds()\n", "4H"),
        vec![Value::Int(14400)]
    );
    assert_eq!(
        run_tf("timeframe.in_seconds()\n", "15"),
        vec![Value::Int(900)]
    );
    assert_eq!(
        run_tf("timeframe.in_seconds()\n", "W"),
        vec![Value::Int(604800)]
    );
    assert_eq!(
        run_tf("timeframe.in_seconds()\n", "M"),
        vec![Value::Int(2592000)]
    );
    assert_eq!(
        run_tf("timeframe.in_seconds()\n", "1S"),
        vec![Value::Int(1)]
    );
}

#[test]
fn in_seconds_empty_arg_falls_back_to_chart() {
    assert_eq!(run("timeframe.in_seconds(\"\")\n"), vec![Value::Int(86400)]);
    assert_eq!(
        run_tf("timeframe.in_seconds(\"\")\n", "W"),
        vec![Value::Int(604800)]
    );
}

#[test]
fn in_seconds_named_variable() {
    let src = "s = \"4H\"\ntimeframe.in_seconds(s)\n";
    assert_eq!(run(src), vec![Value::Int(14400)]);
}

#[test]
fn in_seconds_chart_period_roundtrip() {
    assert_eq!(
        run_tf("timeframe.in_seconds(timeframe.period)\n", "4H"),
        vec![Value::Int(14400)]
    );
    assert_eq!(
        run("timeframe.in_seconds(timeframe.period)\n"),
        vec![Value::Int(86400)]
    );
}

#[test]
fn in_seconds_invalid_errors() {
    for bad in ["BOGUS", "1.5", "10Q", "bogus"] {
        let src = format!("timeframe.in_seconds(\"{bad}\")\n");
        let err = err_bars(&src, &[APR_01]);
        assert!(
            err.message.contains("Invalid timeframe format"),
            "{bad:?}: {err}"
        );
    }
}

#[test]
fn in_seconds_too_many_args_errors() {
    let err = err_bars("timeframe.in_seconds(\"D\", \"W\")\n", &[APR_01]);
    assert!(err.message.contains("timeframe.in_seconds"), "{err}");
}

// ----------------------------------------------------------- from_seconds

#[test]
fn from_seconds_table() {
    let cases = [
        (0, "0"),
        (30, "30"),
        (59, "59"),
        (60, "1"),
        (120, "2"),
        (900, "15"),
        (3540, "59"),
        (3600, "1H"),
        (7200, "2H"),
        (86399, "23H"),
        (86400, "1D"),
        (172800, "2D"),
        (604800, "1W"),
        (1_209_600, "2W"),
        (2_592_000, "4W"), // PYNE quirk: months come back as 30-day weeks
    ];
    for (secs, expect) in cases {
        let src = format!("timeframe.from_seconds({secs})\n");
        assert_eq!(
            run(&src),
            vec![Value::Str(std::rc::Rc::from(expect.to_string()))],
            "from_seconds({secs})"
        );
    }
}

#[test]
fn from_seconds_negative() {
    assert_eq!(
        run("timeframe.from_seconds(-60)\n"),
        vec![Value::Str(std::rc::Rc::from("-60"))]
    );
}

#[test]
fn roundtrip_in_seconds_from_seconds() {
    for tf in ["5", "15", "60", "2H", "1D", "3D", "1W", "2W"] {
        let src = format!("timeframe.from_seconds(timeframe.in_seconds(\"{tf}\"))\n");
        let got = run(&src);
        // in_seconds → seconds → shortest natural unit label
        let secs = match tf {
            "5" | "15" => tf.to_string(),
            "60" => "1H".to_string(),
            "2H" => "2H".to_string(),
            "1D" => "1D".to_string(),
            "3D" => "3D".to_string(),
            "1W" => "1W".to_string(),
            "2W" => "2W".to_string(),
            _ => unreachable!(),
        };
        assert_eq!(got, vec![Value::Str(secs.into())], "roundtrip {tf}");
    }
    assert_eq!(
        run("timeframe.in_seconds(timeframe.from_seconds(86400))\n"),
        vec![Value::Int(86400)]
    );
}

// ---------------------------------------------------------------- change

#[test]
fn change_daily_bars_each_day_is_new() {
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"D\")\n",
            &[APR_01, APR_02, APR_03]
        )),
        vec![true, true, true]
    );
}

#[test]
fn change_daily_boundary_within_day() {
    // Apr 1 00:00, Apr 1 12:00, Apr 2 00:00 → daily changes on bars 0 and 2.
    let noon = APR_01 + 12 * 3600;
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"D\")\n",
            &[APR_01, noon, APR_02]
        )),
        vec![true, false, true]
    );
}

#[test]
fn change_bare_1d_is_calendar_too() {
    assert_eq!(
        bools(&run_bars("timeframe.change(\"1D\")\n", &[APR_01, APR_02])),
        vec![true, true]
    );
}

#[test]
fn change_weekly_iso_boundaries() {
    // Fri w13, Sun w13 (same ISO week) → no change; Mon (w14) → change.
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"W\")\n",
            &[MAR_29, MAR_31, APR_01]
        )),
        vec![true, false, true]
    );
    // Friday of w14 → Monday of w15 (week actually rolls over)
    assert_eq!(
        bools(&run_bars("timeframe.change(\"W\")\n", &[APR_05, APR_08])),
        vec![true, true]
    );
    // ISO week-year rollover: 2024-12-31 and 2025-01-01 are both ISO 2025-W01
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"W\")\n",
            &[DEC_31_2024, JAN_01_2025]
        )),
        vec![true, false]
    );
    // 2023-12-31 is ISO 2023-W52; 2024-01-01 is ISO 2024-W01 → change
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"W\")\n",
            &[DEC_31_2023, JAN_01_2024]
        )),
        vec![true, true]
    );
}

#[test]
fn change_monthly_boundaries() {
    // Apr 1 → Apr 2: same month; Apr → May: new month
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"M\")\n",
            &[APR_01, APR_02, MAY_01, MAY_02]
        )),
        vec![true, false, true, false]
    );
    // 1M alias also resolves on the calendar
    assert_eq!(
        bools(&run_bars("timeframe.change(\"1M\")\n", &[APR_01, MAY_01])),
        vec![true, true]
    );
}

#[test]
fn change_intraday_fixed_buckets() {
    // "4H" = fixed 4h buckets: 00:00 and 03:59 same bucket, 04:00 new bucket.
    let t0 = APR_01; // 2024-04-01 00:00:00 UTC, bucket-aligned
    let bars = [t0, t0 + 3 * 3600 + 59 * 60, t0 + 4 * 3600];
    assert_eq!(
        bools(&run_bars("timeframe.change(\"4H\")\n", &bars)),
        vec![true, false, true]
    );
    // "1" = 1-minute buckets
    let t1 = APR_01 + 31 * 60; // 00:31
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"1\")\n",
            &[t1, t1 + 30, t1 + 60]
        )),
        vec![true, false, true]
    );
    // "1S" = per-second buckets
    assert_eq!(
        bools(&run_bars("timeframe.change(\"1S\")\n", &[t1, t1, t1 + 1])),
        vec![true, false, true]
    );
}

#[test]
fn change_fixed_multiday_buckets() {
    // "3D" is NOT calendar-aligned: fixed 259200s buckets.
    // bucket(Apr 1) = 6604, bucket(Apr 2) = bucket(Apr 3) = 6605, bucket(Apr 5) = 6606.
    assert_eq!(
        bools(&run_bars(
            "timeframe.change(\"3D\")\n",
            &[APR_01, APR_02, APR_03, APR_05]
        )),
        vec![true, true, false, true]
    );
}

#[test]
fn change_single_bar_is_true() {
    for tf in ["D", "W", "M", "1H", "60", "1S"] {
        let src = format!("timeframe.change(\"{tf}\")\n");
        assert_eq!(run_bars(&src, &[APR_01]), vec![Value::Bool(true)], "{tf}");
    }
}

#[test]
fn change_no_args_is_false() {
    assert_eq!(
        run_bars("timeframe.change()\n", &[APR_01, APR_02]),
        vec![Value::Bool(false), Value::Bool(false)]
    );
}

#[test]
fn change_unusable_timeframe_is_false_not_error() {
    for bad in ["BOGUS", "10Q", "1.5"] {
        let src = format!("timeframe.change(\"{bad}\")\n");
        assert_eq!(
            bools(&run_bars(&src, &[APR_01, APR_02, APR_03])),
            vec![false, false, false],
            "{bad}"
        );
    }
}

#[test]
fn change_daily_via_chart_minutes() {
    // minute chart, change("D") trips once at the day boundary
    let t0 = APR_01 + 23 * 3600 + 59 * 60; // 23:59
    let bars = [t0, t0 + 60, t0 + 120];
    assert_eq!(
        bools(&run_bars("timeframe.change(\"D\")\n", &bars)),
        vec![true, true, false] // Apr 1 23:59 → Apr 2 00:00 is a new day
    );
}

#[test]
fn change_var_accumulator() {
    let src = "var days = 0\nif timeframe.change(\"D\")\n    days := days + 1\ndays\n";
    assert_eq!(
        run_bars(src, &[APR_01, APR_01 + 3600, APR_02, APR_03]),
        vec![Value::Int(1), Value::Int(1), Value::Int(2), Value::Int(3)]
    );
}

#[test]
fn change_empty_bars_no_panic() {
    let script = parse("timeframe.change(\"D\")\n").unwrap();
    let out = eval_bars(&script, &[]).unwrap();
    assert_eq!(out, vec![]);
}

// ----------------------------------------------------------- combination

#[test]
fn flags_and_functions_compose() {
    assert_eq!(
        run_tf("timeframe.in_seconds(timeframe.period)\n", "15"),
        vec![Value::Int(900)]
    );
    assert_eq!(
        run_tf("timeframe.in_seconds(timeframe.period)\n", "M"),
        vec![Value::Int(2592000)]
    );
    assert_eq!(
        run("timeframe.from_seconds(timeframe.in_seconds(\"4H\"))\n"),
        vec![Value::Str(std::rc::Rc::from("4H"))]
    );
}

// ------------------------------------------------------ IR / interpreter

#[test]
fn eval_bars_ir_matches_interpreter_flags() {
    for tf in [
        "D", "60", "4H", "W", "M", "1S", "15", "MONTH", "DAY", "2D", "1M",
    ] {
        let script = parse(
            "[timeframe.period, str.tostring(timeframe.multiplier), timeframe.isintraday, timeframe.isdaily, timeframe.isweekly, timeframe.ismonthly, timeframe.isseconds, timeframe.isinseconds, timeframe.isminutes, timeframe.ishours, timeframe.isdwm]\n",
        )
        .unwrap();
        let bars = bars_at(&[APR_01]);
        let interp = pyne::eval::eval_bars_full_with_timeframe(&script, &bars, tf).unwrap();
        let ir = pyne::ir::eval_bars_ir_with_timeframe(&script, &bars, tf).unwrap();
        let norm = |v: &Value| format!("{v}");
        let a: Vec<String> = interp.values.iter().map(norm).collect();
        let b: Vec<String> = ir.values.iter().map(norm).collect();
        assert_eq!(a, b, "IR parity for timeframe {tf:?}");
    }
}

#[test]
fn eval_bars_ir_change_and_calls_match_interpreter() {
    let script = parse(
        "[timeframe.change(\"D\"), timeframe.change(\"W\"), timeframe.in_seconds(\"4H\"), timeframe.from_seconds(3600), timeframe.in_seconds()]\n",
    )
    .unwrap();
    let times = [APR_01, APR_01 + 3600, APR_02];
    let bars = bars_at(&times);
    for tf in ["D", "4H", "60"] {
        let interp = pyne::eval::eval_bars_full_with_timeframe(&script, &bars, tf).unwrap();
        let ir = pyne::ir::eval_bars_ir_with_timeframe(&script, &bars, tf).unwrap();
        let norm = |v: &Value| format!("{v}");
        let a: Vec<String> = interp.values.iter().map(norm).collect();
        let b: Vec<String> = ir.values.iter().map(norm).collect();
        assert_eq!(a, b, "IR parity for timeframe {tf:?}");
    }
}

#[test]
fn eval_bars_ir_change_single_bar() {
    let script = parse("timeframe.change(\"M\")\n").unwrap();
    let bars = bars_at(&[MAY_01]);
    let interp = eval_bars_full(&script, &bars).unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars).unwrap();
    assert_eq!(interp.values, vec![Value::Bool(true)]);
    assert_eq!(ir.values, vec![Value::Bool(true)]);
}

#[test]
fn ir_error_matches_interpreter_error() {
    let script = parse("timeframe.in_seconds(\"BOGUS\")\n").unwrap();
    let bars = bars_at(&[APR_01]);
    let interp = eval_bars_full(&script, &bars).unwrap_err();
    let ir = pyne::ir::eval_bars_ir(&script, &bars).unwrap_err();
    assert_eq!(interp.message, ir.message);
    assert!(
        interp.message.contains("Invalid timeframe format"),
        "{}",
        interp.message
    );
}

#[test]
fn default_entry_points_match_explicit_daily() {
    let script = parse("[timeframe.period, timeframe.multiplier, timeframe.isdaily]\n").unwrap();
    let bars = bars_at(&[APR_01, APR_02]);
    let a = eval_bars_full(&script, &bars).unwrap();
    let b = eval_bars_full_with_timeframe(&script, &bars, "D").unwrap();
    assert_eq!(format!("{:?}", a.values), format!("{:?}", b.values));
    let c = pyne::ir::eval_bars_ir(&script, &bars).unwrap();
    assert_eq!(format!("{:?}", a.values), format!("{:?}", c.values));
    // empty / whitespace timeframe → daily
    let d = eval_bars_full_with_timeframe(&script, &bars, "   ").unwrap();
    assert_eq!(format!("{:?}", a.values), format!("{:?}", d.values));
}

#[test]
fn unknown_member_errors_both_engines() {
    let script = parse("timeframe.bogus\n").unwrap();
    let bars = bars_at(&[APR_01]);
    let interp = eval_bars_full(&script, &bars).unwrap_err();
    let ir = pyne::ir::eval_bars_ir(&script, &bars).unwrap_err();
    assert!(
        interp.message.contains("timeframe.bogus"),
        "{}",
        interp.message
    );
    assert_eq!(interp.message, ir.message);
}

#[test]
fn timeframe_namespace_value_alone_is_not_callable() {
    let script = parse("timeframe\n").unwrap();
    let bars = bars_at(&[APR_01]);
    // inspecting the namespace itself yields a namespace value, not an error
    let out = eval_bars_full(&script, &bars).unwrap();
    assert_eq!(out.values.len(), 1);
}
