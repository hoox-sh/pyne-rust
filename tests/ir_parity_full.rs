// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5h-a — full differential sweep: the five reference suites ported
//! to a shared parity harness. Values, plots, library/exports, error
//! messages and error spans must match `eval_bars_full` exactly.
//!
//! Case sources are extracted verbatim from the reference suites (see
//! each section header). Intentionally excluded:
//!   - `export type T` (IR: explicit error by design; interpreter: records)
//!   - `import foo/bar/1` (IR: `import` unsupported; messages differ)

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::parser::parse;

fn bars2() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
    ]
}

fn bars3() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn bars8() -> Vec<Bar> {
    [10.0, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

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

fn run_battery(cases: &[&str], bars: &[Bar]) {
    for (n, src) in cases.iter().enumerate() {
        let script = parse(src).unwrap_or_else(|e| panic!("case {n} parse failed: {e}\n{src}"));
        let interp = eval_bars_full(&script, bars);
        let ir = pyne::ir::eval_bars_ir(&script, bars);
        match (&interp, &ir) {
            (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "case {n}: {src:?}"),
            (Err(a), Err(b)) => {
                assert_eq!(a.message, b.message, "case {n} message diverges: {src:?}");
                assert_eq!(a.span, b.span, "case {n} span diverges: {src:?}");
            }
            _ => panic!("case {n} diverges: {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
        }
    }
}

const CASES_EVAL_BARS: &[&str] = &[
    r#"close
"#,
    r#"open
"#,
    r#"high - low
"#,
    r#"volume
"#,
    r#"time
"#,
    r#"bar_index
"#,
    r#"barstate.isfirst
"#,
    r#"barstate.islast
"#,
    r#"barstate.isnew
"#,
    r#"barstate.ishistory
"#,
    r#"barstate.isrealtime
"#,
    r#"barstate.islastconfirmedhistory
"#,
    r#"barstate.isnew + barstate.isconfirmed + barstate.islastconfirmedhistory
"#,
    r#"close[0]
"#,
    r#"close + 1
"#,
    r#"close * 2
"#,
    r#"math.abs(open - close)
"#,
    r#"math.max(open, close)
"#,
    r#"if close > 12
    1
else
    0
"#,
    r#"var x = 0
x := x + 1
x
"#,
    r#"var x = bar_index
x
"#,
    r#"var x = close * 10
x
"#,
    r#"varip y = 0
y := y + 1
y
"#,
    r#"var x = 100
if bar_index == 0
    x := 1
x
"#,
    r#"var total = 0
total := total + close
total
"#,
    r#"f() =>
    var x = 0
    x := x + 1
    x
f()
"#,
    r#"f() =>
    var x = 0
    x := x + 1
    x
sum = f() + f() + f()
sum
"#,
    r#"f() =>
    varip y = 0
    y := y + 1
    y
f()
"#,
    r#"f(x) => x + 1
f(close)
"#,
    r#"x = array.from(open, close)
array.get(x, 1)
"#,
    r#"if close > close[1]
    1
else
    0
"#,
    r#"a = close
b = a * 2
var total = 0
total := total + b
total
"#,
    r#"open - close
"#,
    r#"time > 1500
"#,
    r#"var x = 0
if bar_index == 0
    x := 41
x
"#,
    r#"x = 1
if bar_index == 1
    nope_undefined
x
"#,
    r#"nope_undefined
"#,
    r#"if bar_index == 2
    unknown_call()
"#,
    r#"x = 5
x[1]
"#,
    r#"x = 'str'
x[0]
"#,
    r#"barstate.isconfirmed
"#,
    r#"close[1]
"#,
    r#"close[2]
"#,
    r#"close[10]
"#,
    r#"close[-1]
"#,
    r#"c = close
c[1]
"#,
    r#"f() => close[1]
f()
"#,
    r#"total = 0
for i = 1 to 2
    total := total + close[i]
total
"#,
    r#"close[1] + 1
"#,
    r#"nz(close[1], 0)
"#,
    r#"str.tostring(close)
"#,
    r#"c = close
d = c
d[1]
"#,
    r#"'close=' + str.tostring(close)
"#,
    r#"c = close
c[2]
"#,
    r#"c = close
c[1 + 1]
"#,
    // read-before-assignment: must error identically in both backends
    // (regression: IR used to return `na` instead of `undefined name`)
    r#"x = x
"#,
    r#"y = x
x = 1
y
"#,
    // global assigned before use: identical in both backends
    r#"x = 1
x
"#,
];

const CASES_EVAL_SERIES_HISTORY: &[&str] = &[
    r#"x = close * 2
x
"#,
    r#"x = close > 12
if x
    100
else
    200
"#,
    r#"var x = close * 2
x
"#,
    r#"varip x = close * 2
x
"#,
    r#"var v = 0
v := close
v
"#,
    r#"x = 1 + 2
x
"#,
    r#"x = close * 2
[x, x + 1]
"#,
    r#"var x = close * 2
x[1]
"#,
    r#"x = 1 + 2
x[1]
"#,
    r#"x = "s"
x[0]
"#,
    r#"x = close * 2
x["s"]
"#,
    r#"x = close * 2
x[1]
"#,
    r#"close[1][1]
"#,
    r#"h = high - low
x = h * 2
x[1]
"#,
    r#"x = close * 2
y = x * 2
y[1]
"#,
    r#"close + close
"#,
    r#"a = close * 2
b = a
b[1]
"#,
    r#"x = close
y = x
z = y
z[1]
"#,
    r#"x = close > 12
x
"#,
    r#"x = close > 12 and close < 100
x
"#,
    r#"x = close[1] > 12
x
"#,
    r#"x = close * 0 / 0
x
"#,
    r#"x = close * na
x
"#,
    r#"y = ta.sma(close, 2)
y[1]
"#,
    r#"y = ta.sma(close, 2)
y + 1
"#,
    r#"f(s) => ta.sma(s, 2)
x = f(close)
x
"#,
    r#"f(s) => ta.sma(s, 2)
x = f(close)
x[1]
"#,
    r#"f() => close * 2
f()[1]
"#,
    r#"f() => close * 2
y = f()
y[1]
"#,
    r#"f() => close * 2
y = f() + f()
y
"#,
    r#"t = 0.0
for i = 1 to 2
    t := close * i
t
"#,
    r#"t = 0.0
for i = 1 to 2
    t := t + close[i]
t
"#,
    r#"y = 0.0
if close > 12
    y := close * 3
else
    y := close * 4
y[1]
"#,
    r#"close[100]
"#,
    r#"nz(close * 2)
"#,
    r#"na(close[1])
"#,
    r#"x = high - low
x[1]
"#,
];

const CASES_EVAL_TA: &[&str] = &[
    r#"ta.sma(close, 3)
"#,
    r#"ta.sma(7, 3)
"#,
    r#"ta.sma(close, 2)
"#,
    r#"ta.ema(close, 3)
"#,
    r#"ta.rma(close, 3)
"#,
    r#"ta.stdev(close, 3)
"#,
    r#"ta.stdev.p(close, 3)
"#,
    r#"ta.stdev(close, 3, false)
"#,
    r#"ta.highest(close, 3)
"#,
    r#"ta.lowest(close, 3)
"#,
    r#"ta.highest(close, 1)
"#,
    r#"ta.change(close)
"#,
    r#"ta.mom(close, 3)
"#,
    r#"ta.crossover(close, 25.0)
"#,
    r#"ta.crossunder(close, 25.0)
"#,
    r#"ta.cross(close, 25.0)
"#,
    r#"ta.crossover(ta.sma(close, 2), ta.sma(close, 4))
"#,
    r#"ta.barssince(close > 30.0)
"#,
    r#"ta.barssince(close > 1000.0)
"#,
    r#"ta.valuewhen(close > 30.0, close, 0)
"#,
    r#"ta.valuewhen(close > 30.0, close, 1)
"#,
    r#"ta.rising(close, 2)
"#,
    r#"ta.falling(close, 2)
"#,
    r#"ta.tr()
"#,
    r#"ta.atr(3)
"#,
    r#"ta.rsi(close, 3)
"#,
    r#"ta.rsi(close, 14)
"#,
    r#"a = ta.sma(close, 2)
b = ta.sma(close, 2)
(na(a) and na(b)) or a == b
"#,
    r#"f() => ta.sma(close, 2)
a = f()
b = f()
a + b
"#,
    r#"f() => ta.sma(close, 2)
g() => ta.sma(close, 2)
[f(), g()]
"#,
    r#"s = input.source(close)
ta.sma(s, 2)
"#,
    r#"s = input.source(7)
s
"#,
    r#"x = na
if bar_index == 2
    x := close
else
    x := na
ta.sma(x, 2)
"#,
    r#"a = bar_index == 3 ? na : close
ta.crossover(a, 25.0)
"#,
    r#"ta.nosuch(close)
"#,
    r#"ta.sma(close)
"#,
    r#"ta.sma(close, 0)
"#,
    r#"ta.sma(close, 'x')
"#,
    r#"ta.sma(close, na)
"#,
    r#"ta.cross(close)
"#,
    r#"ta.tr(close)
"#,
    r#"ta.stdev(close, 3, "x")
"#,
    r#"ta.valuewhen(close > 30, close, 'x')
"#,
    r#"ta.atr(0)
"#,
];

const CASES_EVAL_TA_EXTRA: &[&str] = &[
    r#"ta.wma(close, 3)
"#,
    r#"ta.wma(close, 2)
"#,
    r#"ta.wma(close * 0 + 7, 3)
"#,
    r#"ta.highestbars(close, 3)
"#,
    r#"ta.lowestbars(close, 3)
"#,
    r#"ta.highestbars(close * 0 + 1, 3)
"#,
    r#"ta.lowestbars(close * 0 + 1, 3)
"#,
    r#"ta.highestbars(3)
"#,
    r#"ta.lowestbars(3)
"#,
    r#"ta.bb(close, 3, 2)
"#,
    r#"[m, u, l] = ta.bb(close, 3, 2)
[m, u, l]
"#,
    r#"ta.bbw(close, 3, 2)
"#,
    r#"ta.bbw(close, 3, 0)
"#,
    r#"ta.bb(close, 3, 0)
"#,
    r#"m = 2.0
ta.bb(close, 3, m)
"#,
    r#"m = close * 0 + 2
ta.bb(close, 3, m)
"#,
    r#"a = ta.bb(close, 3, 2)
b = ta.bb(close, 3, 3)
a[0] == b[0]
"#,
    r#"a = ta.bb(close, 3, 2)
b = ta.bb(close, 3, 3)
a[1] == b[1]
"#,
    r#"ta.macd(close, 3, 6, 3)
"#,
    r#"[m, s, h] = ta.macd(close, 3, 6, 3)
m
"#,
    r#"[m, s, h] = ta.macd(close, 3, 6, 3)
s
"#,
    r#"[m, s, h] = ta.macd(close, 3, 6, 3)
h
"#,
    r#"x = ta.macd(close, 3, 6, 3)
x[0]
"#,
    r#"x = ta.macd(close, 3, 6, 3)
x[2]
"#,
    r#"a = ta.macd(close, 3, 6, 3)
b = ta.macd(close, 3, 6, 3)
array.sum(a) == array.sum(b)
"#,
    r#"m
"#,
    r#"ta.wma(close)
"#,
    r#"ta.stoch(3)
"#,
    r#"ta.stoch(2, 5)
"#,
    r#"ta.stoch(close, high, low, 3)
"#,
    r#"ta.dmi(2, 2)
"#,
    r#"[p, m, a] = ta.dmi(2, 2)
p + m + a
"#,
    r#"ta.dmi(high, low, close, 3)
"#,
    r#"ta.supertrend(1.5, 3)
"#,
    r#"[s, d] = ta.supertrend(1.5, 3)
s + d
"#,
    r#"ta.kc(close, 3, 1.5)
"#,
    r#"[m, u, l] = ta.kc(close, 3, 1.5)
u - l
"#,
    r#"ta.kcw(close, 3, 1.5)
"#,
    r#"ta.kc(high, low, close, 3, 2.0)
"#,
    r#"ta.linreg(close, 3)
"#,
    r#"ta.linreg(close, 3, 2)
"#,
    r#"ta.vwma(close, 3)
"#,
    r#"ta.vwma(3)
"#,
    r#"ta.vwma(close, volume, 3)
"#,
    r#"ta.alma(close, 4)
"#,
    r#"ta.alma(close, 3, 0.5, 2.0)
"#,
    r#"ta.swma(close)
"#,
    r#"x = bar_index == 4 ? na : close
ta.linreg(x, 3)
"#,
    r#"x = bar_index == 4 ? na : close
ta.swma(x)
"#,
    r#"x = bar_index == 4 ? na : close
ta.kc(x, 3, 1.5)
"#,
    r#"ta.bb(close, 3)
"#,
    r#"ta.bb(close, 3, "x")
"#,
    r#"ta.bb(close, 3, true)
"#,
    r#"ta.bb(close, 0, 2)
"#,
    r#"ta.macd(close, 3, 6)
"#,
    r#"ta.macd(close, 0, 6, 3)
"#,
    r#"ta.macd(close, 3, 6, 2.5)
"#,
    r#"ta.highestbars(close, 0)
"#,
    r#"ta.highestbars(close, "3")
"#,
    r#"ta.highestbars(close, 3, 4)
"#,
    r#"ta.wma(close, -1)
"#,
    r#"ta.stoch(close, 3)
"#,
    r#"ta.supertrend(1.5, 0)
"#,
    r#"ta.kc(close, 3, "x")
"#,
    r#"ta.linreg(close)
"#,
    r#"ta.vwma(close, 2.5)
"#,
    r#"ta.alma(close)
"#,
    r#"ta.swma(close, 2)
"#,
];

const CASES_EVAL_PLOTS: &[&str] = &[
    r#"plot(close)
"#,
    r#"plot(close, "My Plot")
"#,
    r#"plot(close, title="Named")
"#,
    r#"plot(close, "Pos", color=#ff0000, linewidth=2)
"#,
    r#"plot(close, join=true, display=4, trackprice=true)
"#,
    r#"plot(close > 12)
"#,
    r#"f() => plot(close)
f()
f()
"#,
    r#"plotshape(close > 12, style="triangleup", location="belowbar", offset=-1)
"#,
    r#"plotchar(close, "mark", "A")
"#,
    r#"plotcandle(open, high, low, close, "candles")
"#,
    r#"plotbar(open, high, low, close)
"#,
    r#"hline(42.5, "mid")
"#,
    r#"hline(na)
"#,
    r#"p1 = hline(10.0)
p2 = hline(20.0)
fill(p1, p2, color=#00ff00)
"#,
    r#"p1 = plot(close)
p2 = plot(open)
fill(p1, p2)
"#,
    r#"bgcolor(#123456)
"#,
    r#"barcolor(close > 12 ? #00ff00 : #ff0000)
"#,
    r#"bgcolor(na)
"#,
    r#"x = request.security("NASDAQ:AAPL", "60", close)
x
"#,
    r#"x = request.security("X", "60", close)
nz(x, 7.5)
"#,
    r#"x = request.security("X", "60", close, gaps=1, lookahead=0)
x
"#,
    r#"library("mylib", overlay=true)
"#,
    r#"export f(x) => x * 2
export t = 42
"#,
    r#"export method m(self) => 1
"#,
    r#"plot(close, linewidth=2.0)
"#,
    r#"x = close * 2
x
"#,
    r#"plotchar(close, "t", char="ab")
"#,
    r#"plotchar(close, "t", "ab")
"#,
    r#"plotcandle(open, high, low)
"#,
    r#"fill(999, hline(10.0))
"#,
    r#"h = hline(10.0)
fill(h, 42)
"#,
    r#"fill("a", hline(10.0))
"#,
    r#"bgcolor()
"#,
    r#"request.security("X", "60")
"#,
    r#"request.security(close, "60", close)
"#,
    r#"request.earnings("AAPL")
"#,
    r#"library("a")
library("b")
"#,
    r#"library(42)
"#,
    r#"library()
"#,
    r#"plot(close, notanarg=1)
"#,
    r#"plot(close, linewidth="thick")
"#,
    r#"plot(close, linewidth=2.5)
"#,
    r#"bgcolor(#ff0000, 1, true, 1, "t", 1, 1)
"#,
    r#"plot(close, "pos", title="named")
"#,
    r#"barcolor()
"#,
    r#"request.security("X", 1.5, close)
"#,
];

#[test]
fn eval_bars_battery() {
    run_battery(CASES_EVAL_BARS, &bars3());
}

#[test]
fn eval_series_history_battery() {
    run_battery(CASES_EVAL_SERIES_HISTORY, &bars3());
}

#[test]
fn eval_ta_battery() {
    run_battery(CASES_EVAL_TA, &bars8());
}

#[test]
fn eval_ta_extra_battery() {
    run_battery(CASES_EVAL_TA_EXTRA, &bars8());
}

#[test]
fn eval_plots_battery() {
    run_battery(CASES_EVAL_PLOTS, &bars2());
}

#[test]
fn intentional_divergences_documented() {
    // `export type` — IR rejects with a span'd error (5f review ruling);
    // the interpreter records the export. Intentional.
    let src = "export type T\n    float x\n";
    let script = parse(src).unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars2()).unwrap_err();
    assert!(ir.message.contains("export type"), "{ir}");
    assert!(
        eval_bars_full(&script, &bars2()).is_ok(),
        "interpreter must accept export type"
    );
    // `import` — both backends reject; messages intentionally differ for now.
    let src = "import foo/bar/1\n";
    let script = parse(src).unwrap();
    assert!(eval_bars_full(&script, &bars2()).is_err());
    assert!(pyne::ir::eval_bars_ir(&script, &bars2()).is_err());
}
