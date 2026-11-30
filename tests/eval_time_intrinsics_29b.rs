// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 29b: bare v6 time intrinsics — `timenow`, `time_close`,
//! `time_tradingday`, `year`, `month`, `weekofyear`, `dayofyear`,
//! `dayofmonth`, `dayofweek`, `hour`, `minute`, `second`,
//! `last_bar_index`, `last_bar_time`.
//!
//! Both engines must agree. Bars are pinned to known UTC epochs:
//!   bar0 = 1970-01-01 00:00:00Z (Thursday; epoch 0)
//!   bar1 = 2000-02-29 00:00:00Z (Tuesday, ISO week 9, yday 60)
//!   bar2 = 2023-11-14 22:13:20Z (Tuesday, ISO week 46, yday 318)
//!   bar3 = 2024-01-07 09:00:00Z (Sunday, ISO week 1, yday 7)

use pyne::eval::{eval_bars, eval_script, Bar, Value};
use pyne::ir::{eval_bars_ir, eval_script_ir};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let times = [0i64, 951782400, 1700000000, 1704618000];
    times
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            Bar::new(
                100.0 + i as f64,
                101.0 + i as f64,
                99.0 + i as f64,
                100.0 + i as f64,
                1000.0,
                t,
            )
        })
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    let s = parse(src).unwrap();
    eval_bars(&s, &bars()).unwrap()
}

fn run_ir(src: &str) -> Vec<Value> {
    let s = parse(src).unwrap();
    eval_bars_ir(&s, &bars()).unwrap().values
}

fn ints(src: &str) -> (Vec<IntOrNa>, Vec<IntOrNa>) {
    fn conv(vs: Vec<Value>) -> Vec<IntOrNa> {
        vs.into_iter()
            .map(|v| match v {
                Value::Int(i) => IntOrNa::Int(i),
                Value::Na => IntOrNa::Na,
                other => panic!("expected int or na, got {other:?}"),
            })
            .collect()
    }
    (conv(run(src)), conv(run_ir(src)))
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum IntOrNa {
    Int(i64),
    Na,
}
use IntOrNa::{Int, Na};

fn both(src: &str, expected: &[IntOrNa]) {
    let (a, b) = ints(src);
    assert_eq!(&a, expected, "interpreter: {src:?}");
    assert_eq!(&a, &b, "IR vs interpreter divergence: {src:?}");
}

#[test]
fn calendar_components_per_bar() {
    both("year\n", &[Int(1970), Int(2000), Int(2023), Int(2024)]);
    both("month\n", &[Int(1), Int(2), Int(11), Int(1)]);
    both("dayofmonth\n", &[Int(1), Int(29), Int(14), Int(7)]);
    both("dayofyear\n", &[Int(1), Int(60), Int(318), Int(7)]);
    both("dayofweek\n", &[Int(5), Int(3), Int(3), Int(1)]); // Pine: 1=Sun..7=Sat
    both("weekofyear\n", &[Int(1), Int(9), Int(46), Int(1)]);
    both("hour\n", &[Int(0), Int(0), Int(22), Int(9)]);
    both("minute\n", &[Int(0), Int(0), Int(13), Int(0)]);
    both("second\n", &[Int(0), Int(0), Int(20), Int(0)]);
}

#[test]
fn time_tradingday_is_utc_midnight() {
    both(
        "time_tradingday\n",
        &[Int(0), Int(951782400), Int(1699920000), Int(1704585600)],
    );
}

#[test]
fn time_close_is_next_bar_open_then_plus_one_day() {
    both(
        "time_close\n",
        &[
            Int(951782400),
            Int(1700000000),
            Int(1704618000),
            Int(1704704400),
        ],
    );
}

#[test]
fn last_bar_index_and_time_are_constant() {
    both("last_bar_index\n", &[Int(3), Int(3), Int(3), Int(3)]);
    both("last_bar_time\n", &[Int(1704618000); 4]);
}

#[test]
fn timenow_is_host_wall_clock_seconds() {
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for values in [run("timenow\n"), run_ir("timenow\n")] {
        for v in &values {
            match v {
                Value::Int(t) => {
                    assert!(*t >= before - 5, "timenow {t} before test start {before}");
                    assert!(
                        *t < before + 3600,
                        "timenow {t} unreasonably far in the future"
                    );
                }
                other => panic!("timenow must be Int, got {other:?}"),
            }
        }
    }
}

#[test]
fn intrinsics_are_series_with_history() {
    // previous bar's year; na on bar 0
    both("year[1]\n", &[Na, Int(1970), Int(2000), Int(2023)]);
    both(
        "time_close[1]\n",
        &[Na, Int(951782400), Int(1700000000), Int(1704618000)],
    );
    both("hour[2]\n", &[Na, Na, Int(0), Int(0)]);
    both(
        "last_bar_time[1]\n",
        &[Na, Int(1704618000), Int(1704618000), Int(1704618000)],
    );
}

#[test]
fn headless_placeholders_are_zero() {
    for name in [
        "timenow",
        "time_close",
        "time_tradingday",
        "year",
        "month",
        "weekofyear",
        "dayofyear",
        "dayofmonth",
        "dayofweek",
        "hour",
        "minute",
        "second",
        "last_bar_index",
        "last_bar_time",
    ] {
        let s = format!("{name}\n");
        let a = {
            let p = parse(&s).unwrap();
            eval_script(&p).unwrap()
        };
        let b = {
            let p = parse(&s).unwrap();
            eval_script_ir(&p).unwrap()
        };
        assert_eq!(a, Value::Int(0), "headless {name} (interpreter)");
        assert_eq!(b, Value::Int(0), "headless {name} (IR)");
    }
}

#[test]
fn ir_and_interpreter_agree_on_full_script() {
    let src = "s = year * 10000 + month * 100 + dayofmonth\ns\n";
    let a = run(src);
    let b = run_ir(src);
    assert_eq!(a.len(), 4);
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        assert_eq!(x, y, "bar {i}");
    }
    assert_eq!(a[0], Value::Int(19700101));
    assert_eq!(a[1], Value::Int(20000229));
    assert_eq!(a[2], Value::Int(20231114));
    assert_eq!(a[3], Value::Int(20240107));
}
