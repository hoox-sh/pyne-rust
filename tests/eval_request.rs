// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 29c: `request.*` namespace — provider contract, `request.security`
//! barmerge semantics, `security_lower_tf`, fundamentals, `request.seed`.
//!
//! A deterministic mock provider backs every test; both engines (interpreter
//! and IR) are exercised and must agree.

use pyne::eval::{
    eval_bars_with_options, eval_script, Bar, EvalOptions, FundamentalKind, FundamentalParams,
    RequestError, RequestProvider, Value,
};
use pyne::ir::eval_bars_ir_with_timeframe_and_options;
use pyne::parser::parse;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const T0: i64 = 1704067200; // 2024-01-01 00:00:00 UTC (Monday)

fn chart_bars() -> Vec<Bar> {
    (0..8)
        .map(|i| {
            let c = 100.0 + i as f64;
            Bar::new(
                c - 2.0,
                c + 5.0,
                c - 5.0,
                c,
                1000.0 * (i + 1) as f64,
                T0 + i * 86_400,
            )
        })
        .collect()
}

fn msft_daily() -> Vec<Bar> {
    (0..8)
        .map(|i| {
            let c = 1000.0 + 10.0 * i as f64;
            Bar::new(
                c - 1.0,
                c + 5.0,
                c - 5.0,
                c,
                5000.0 * (i + 1) as f64,
                T0 + i * 86_400,
            )
        })
        .collect()
}

fn msft_weekly() -> Vec<Bar> {
    vec![
        Bar::new(1000.0, 1500.0, 950.0, 1400.0, 7000.0, T0),
        Bar::new(1405.0, 1600.0, 1350.0, 1550.0, 3000.0, T0 + 7 * 86_400),
    ]
}

fn msft_hourly() -> Vec<Bar> {
    vec![
        Bar::new(100.0, 101.0, 99.5, 100.5, 10.0, T0),
        Bar::new(100.5, 101.5, 100.0, 101.25, 10.0, T0 + 3600),
        Bar::new(101.25, 103.0, 101.0, 102.75, 10.0, T0 + 7200),
        Bar::new(200.0, 201.0, 199.5, 200.5, 10.0, T0 + 86_400),
        Bar::new(200.5, 202.0, 200.0, 201.5, 10.0, T0 + 86_400 + 3600),
    ]
}

#[derive(Debug)]
struct MockProvider {
    bars: HashMap<(String, String), Vec<Bar>>,
    fundamentals: HashMap<(FundamentalKind, String), f64>,
    failing: Vec<(String, String)>,
    calls: Mutex<Vec<(String, String)>>,
}

impl Default for MockProvider {
    fn default() -> Self {
        let mut bars = HashMap::new();
        bars.insert(("MSFT".into(), "D".into()), msft_daily());
        bars.insert(("MSFT".into(), "W".into()), msft_weekly());
        bars.insert(("MSFT".into(), "60".into()), msft_hourly());
        let mut fundamentals = HashMap::new();
        fundamentals.insert((FundamentalKind::Dividends, "MSFT".into()), 0.75);
        fundamentals.insert((FundamentalKind::Earnings, "MSFT".into()), 2.95);
        fundamentals.insert((FundamentalKind::Splits, "MSFT".into()), 2.0);
        fundamentals.insert(
            (FundamentalKind::Financial, "MSFT".into()),
            391_000_000_000.0,
        );
        fundamentals.insert((FundamentalKind::Quandl, "EIA/PET_RWTC_D".into()), 82.5);
        fundamentals.insert((FundamentalKind::Economic, "US".into()), 3.7);
        fundamentals.insert((FundamentalKind::CurrencyRate, "USD/EUR".into()), 1.0868);
        Self {
            bars,
            fundamentals,
            failing: vec![("earnings".into(), "BOOM".into())],
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl RequestProvider for MockProvider {
    fn security_bars(&self, symbol: &str, timeframe: &str) -> Result<Vec<Bar>, RequestError> {
        self.calls
            .lock()
            .unwrap()
            .push((symbol.to_string(), timeframe.to_string()));
        if self
            .failing
            .iter()
            .any(|(s, tf)| s == symbol && tf == timeframe)
        {
            return Err(RequestError::Unavailable(symbol.to_string()));
        }
        self.bars
            .get(&(symbol.to_string(), timeframe.to_string()))
            .cloned()
            .ok_or_else(|| RequestError::Unavailable(format!("{symbol} {timeframe}")))
    }

    fn fundamental(
        &self,
        kind: FundamentalKind,
        symbol: &str,
        _params: &FundamentalParams,
    ) -> Result<Option<f64>, RequestError> {
        if self.failing.iter().any(|(k, s)| k == symbol && s == "BOOM") {
            return Err(RequestError::Failed("boom".into()));
        }
        Ok(self.fundamentals.get(&(kind, symbol.to_string())).copied())
    }
}

fn opts(provider: Arc<MockProvider>) -> EvalOptions {
    EvalOptions::default().with_request_provider(provider)
}

fn run_both(src: &str, provider: Arc<MockProvider>) -> (Vec<Value>, Vec<Value>) {
    let bars = chart_bars();
    let options = opts(provider);
    let s = parse(src).expect("parse");
    let interp = eval_bars_with_options(&s, &bars, &options).expect("interp eval");
    let ir = eval_bars_ir_with_timeframe_and_options(&s, &bars, "D", &options)
        .expect("ir eval")
        .values;
    // engine agreement (NaN == NaN for our purposes)
    assert_eq!(
        format!("{interp:?}"),
        format!("{ir:?}"),
        "engine divergence for {src:?}\ninterp={interp:?}\nir={ir:?}"
    );
    (interp, ir)
}

fn f(v: &Value) -> f64 {
    match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        other => panic!("expected number, got {other:?}"),
    }
}

fn is_na(v: &Value) -> bool {
    matches!(v, Value::Na)
}

// ───────────────────────── request.security ─────────────────────────

#[test]
fn security_no_provider_is_na() {
    let (a, _) = run_both(
        "x = request.security(\"MSFT\", \"D\", \"close\")\nx\n",
        Arc::new(MockProvider::default()), // provider present but no crash; see other tests
    );
    // with a provider present but foreign symbol WILL return data; use a
    // symbol with no data for the na case
    let (b, _) = run_both(
        "x = request.security(\"UNKNOWN\", \"D\", \"close\")\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(b.iter().all(is_na), "unknown symbol must be na, got {b:?}");
    let _ = a;
}

#[test]
fn security_no_provider_configured_is_na() {
    // Default options carry the NoopRequestProvider.
    let bars = chart_bars();
    let s = parse("x = request.security(\"MSFT\", \"D\", \"close\")\nx\n").unwrap();
    let out = eval_bars_with_options(&s, &bars, &EvalOptions::default()).unwrap();
    assert!(out.iter().all(is_na));
}

#[test]
fn security_same_symbol_same_tf_passthrough() {
    let (got, _) = run_both(
        "x = request.security(\"AAPL\", \"D\", \"close\")\nx\n",
        Arc::new(MockProvider::default()),
    );
    let expected: Vec<f64> = (0..8).map(|i| 100.0 + i as f64).collect();
    let got: Vec<f64> = got.iter().map(f).collect();
    assert_eq!(got, expected);
}

#[test]
fn security_foreign_same_tf_provider_values() {
    let (got, _) = run_both(
        "x = request.security(\"MSFT\", \"D\", \"close\")\nx\n",
        Arc::new(MockProvider::default()),
    );
    let got: Vec<f64> = got.iter().map(f).collect();
    let expected: Vec<f64> = (0..8).map(|i| 1000.0 + 10.0 * i as f64).collect();
    assert_eq!(got, expected);
}

#[test]
fn security_coarser_tf_lookahead_off() {
    // default lookahead_off: only completed buckets are visible
    let (got, _) = run_both(
        "x = request.security(\"MSFT\", \"W\", \"close\")\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(
        got[..7].iter().all(is_na),
        "week 1 must be na (bucket not complete): {got:?}"
    );
    assert_eq!(f(&got[7]), 1400.0);
}

#[test]
fn security_coarser_tf_lookahead_on() {
    let (got, _) = run_both(
        "x = request.security(\"MSFT\", \"W\", \"close\", 0, true)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(got[..7].iter().all(|v| f(v) == 1400.0));
    assert_eq!(f(&got[7]), 1550.0);
}

#[test]
fn security_coarser_tf_gaps_on_lookahead_off() {
    let (got, _) = run_both(
        "x = request.security(\"MSFT\", \"W\", \"close\", true, false)\nx\n",
        Arc::new(MockProvider::default()),
    );
    // only first chart bar of each bucket carries a value
    assert!(got[..7].iter().all(is_na), "{got:?}");
    assert_eq!(f(&got[7]), 1400.0);
}

#[test]
fn security_coarser_tf_gaps_on_lookahead_on() {
    let (got, _) = run_both(
        "x = request.security(\"MSFT\", \"W\", \"close\", true, true)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert_eq!(f(&got[0]), 1400.0);
    assert!(got[1..7].iter().all(is_na), "{got:?}");
    assert_eq!(f(&got[7]), 1550.0);
}

#[test]
fn security_same_symbol_coarser_tf_uses_chart_bars() {
    // same symbol, no provider involved: bucket the chart bars weekly
    let (off, _) = run_both(
        "x = request.security(\"AAPL\", \"W\", \"close\")\nx\n",
        Arc::new(MockProvider::default()), // provider must NOT be consulted
    );
    assert!(off[..7].iter().all(is_na));
    assert_eq!(f(&off[7]), 106.0); // close of Jan 7
    let (on, _) = run_both(
        "x = request.security(\"AAPL\", \"W\", \"close\", 0, true)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(on[..7].iter().all(|v| f(v) == 106.0));
    assert_eq!(f(&on[7]), 107.0);
}

#[test]
fn security_finer_tf_is_na() {
    let (got, _) = run_both(
        "x = request.security(\"MSFT\", \"60\", \"close\")\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(got.iter().all(is_na));
}

#[test]
fn security_series_expression_same_tf_passthrough() {
    let (got, _) = run_both(
        "x = request.security(\"AAPL\", \"D\", close * 2)\nx\n",
        Arc::new(MockProvider::default()),
    );
    let got: Vec<f64> = got.iter().map(f).collect();
    assert_eq!(
        got,
        (0..8).map(|i| 200.0 + 2.0 * i as f64).collect::<Vec<_>>()
    );
}

#[test]
fn security_lookahead_on_series_expression_is_na() {
    // expressions are evaluated on chart bars; the HTF bucket's final value
    // is unknowable before it closes — documented divergence: na
    let (got, _) = run_both(
        "x = request.security(\"AAPL\", \"W\", close * 2, 0, true)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(got.iter().all(is_na));
}

#[test]
fn security_lookahead_off_series_expression_reads_prev_bucket() {
    // coarser tf, series expression: value at last bar of previous bucket
    let (got, _) = run_both(
        "x = request.security(\"AAPL\", \"W\", close)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(got[..7].iter().all(is_na));
    assert_eq!(f(&got[7]), 106.0);
}

#[test]
fn security_provider_is_cached_per_run() {
    let provider = Arc::new(MockProvider::default());
    let _ = run_both(
        "x = request.security(\"MSFT\", \"D\", \"close\")\nx\n",
        Arc::clone(&provider),
    );
    let d_calls = provider
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(s, tf)| s == "MSFT" && tf == "D")
        .count();
    // one fetch per engine (interpreter + IR each run once), not per bar
    assert_eq!(d_calls, 2, "expected one fetch per engine, got {d_calls}");
}

// ──────────────────── security_lower_tf ────────────────────

fn as_str_array(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(a) => a
            .borrow()
            .iter()
            .map(|v| match v {
                Value::Float(f) => *f,
                Value::Int(i) => *i as f64,
                other => panic!("unexpected element {other:?}"),
            })
            .collect(),
        other => panic!("expected array, got {other:?}"),
    }
}

#[test]
fn security_lower_tf_returns_bucket_arrays() {
    let (got_interp, _) = run_both(
        "a = request.security_lower_tf(\"MSFT\", \"60\", \"close\")\na\n",
        Arc::new(MockProvider::default()),
    );
    let expected: Vec<Vec<f64>> = vec![
        vec![100.5, 101.25, 102.75], // Jan 1
        vec![200.5, 201.5],          // Jan 2
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    ];
    let got: Vec<Vec<f64>> = got_interp.iter().map(as_str_array).collect();
    assert_eq!(got, expected);
}

#[test]
fn security_lower_tf_non_string_expression_uses_close() {
    let (got, _) = run_both(
        "a = request.security_lower_tf(\"MSFT\", \"60\", close * 2)\na\n",
        Arc::new(MockProvider::default()),
    );
    let first = as_str_array(&got[0]);
    assert_eq!(first, vec![100.5, 101.25, 102.75]);
}

#[test]
fn security_lower_tf_no_provider_is_na() {
    let bars = chart_bars();
    let s = parse("a = request.security_lower_tf(\"MSFT\", \"60\", \"close\")\na\n").unwrap();
    let out = eval_bars_with_options(&s, &bars, &EvalOptions::default()).unwrap();
    assert!(out.iter().all(is_na));
}

#[test]
fn security_lower_tf_same_symbol_uses_chart_bars() {
    // same symbol + same tf → each bucket holds exactly the chart bar
    let (got, _) = run_both(
        "a = request.security_lower_tf(\"AAPL\", \"D\", \"close\")\na\n",
        Arc::new(MockProvider::default()),
    );
    let expected: Vec<Vec<f64>> = (0..8).map(|i| vec![100.0 + i as f64]).collect();
    let got: Vec<Vec<f64>> = got.iter().map(as_str_array).collect();
    assert_eq!(got, expected);
}

// ──────────────────────── fundamentals ────────────────────────

#[test]
fn fundamentals_hit_provider() {
    let calls = [
        ("dividends", "\"MSFT\"", "0.75"),
        ("earnings", "\"MSFT\"", "2.95"),
        ("splits", "\"MSFT\"", "2.0"),
        ("financial", "\"MSFT\"", "391000000000"),
        ("quandl", "\"EIA/PET_RWTC_D\"", "82.5"),
        ("economic", "\"US\"", "3.7"),
        ("currency_rate", "\"USD\", \"EUR\"", "1.0868"),
    ];
    for (name, args, want) in calls {
        let src = format!("x = request.{name}({args})\nx\n");
        let provider = Arc::new(MockProvider::default());
        let (got, _) = run_both(&src, provider);
        assert_eq!(f(&got[0]), want.parse::<f64>().unwrap(), "{name}");
    }
}

#[test]
fn fundamentals_nan_when_no_data() {
    for (name, sym) in [
        ("dividends", "ZZZZ"),
        ("earnings", "BOOM"), // provider error → na
        ("splits", "ZZZZ"),
        ("financial", "ZZZZ"),
        ("quandl", "ZZZZ"),
        ("economic", "ZZZZ"),
        ("currency_rate", "XXX/YYY"),
    ] {
        let src = format!("x = request.{name}(\"{sym}\")\nx\n");
        let (got, _) = run_both(&src, Arc::new(MockProvider::default()));
        assert!(
            got.iter().all(is_na),
            "{name}({sym}) must be na, got {got:?}"
        );
    }
}

#[test]
fn fundamentals_no_provider_is_na() {
    let bars = chart_bars();
    for name in [
        "dividends",
        "earnings",
        "splits",
        "financial",
        "quandl",
        "economic",
        "currency_rate",
    ] {
        let s = parse(&format!("x = request.{name}(\"MSFT\")\nx\n")).unwrap();
        let out = eval_bars_with_options(&s, &bars, &EvalOptions::default()).unwrap();
        assert!(
            out.iter().all(is_na),
            "{name} must be na without a provider"
        );
    }
}

#[test]
fn request_seed_reseeds_run_prng() {
    let src = "request.seed(42)\nr1 = math.random()\nr2 = math.random()\nr1 + r2 * 0\n";
    let (a, _) = run_both(src, Arc::new(MockProvider::default()));
    let (b, _) = run_both(src, Arc::new(MockProvider::default()));
    for (x, y) in a.iter().zip(b.iter()) {
        assert_eq!(x, y, "reseeded runs must agree");
    }
}

#[test]
fn request_seed_returns_na() {
    let (got, _) = run_both(
        "x = request.seed(1)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(got.iter().all(is_na));
}

// ─────────────────────── errors / arg binding ───────────────────────

#[test]
fn non_string_symbol_is_a_spanned_error() {
    let s = parse("x = request.security([1], \"D\", \"close\")\n").unwrap();
    let err = eval_bars_with_options(&s, &chart_bars(), &opts(Arc::new(MockProvider::default())))
        .unwrap_err();
    assert!(err.message.contains("symbol"), "{err}");
    assert!(err.span.is_some());
    let s_ir = parse("x = request.security([1], \"D\", \"close\")\n").unwrap();
    let err2 = pyne::ir::eval_bars_ir(&s_ir, &chart_bars()).unwrap_err();
    assert!(err2.message.contains("symbol"), "{err2}");
    assert!(err2.span.is_some());
}

#[test]
fn bad_timeframe_is_a_spanned_error_or_na_with_flag() {
    let opts = opts(Arc::new(MockProvider::default()));
    let s = parse("x = request.security(\"MSFT\", \"bogus\", \"close\")\nx\n").unwrap();
    let err = eval_bars_with_options(&s, &chart_bars(), &opts).unwrap_err();
    assert!(err.message.contains("unrecognized timeframe"), "{err}");
    assert!(err.span.is_some());
    // ignore_invalid_symbol=true downgrades to na
    let (got, _) = run_both(
        "x = request.security(\"MSFT\", \"bogus\", \"close\", 0, 0, true)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(got.iter().all(is_na));
}

#[test]
fn unknown_request_member_errors() {
    let s = parse("request.bogus(\"MSFT\")\n").unwrap();
    let err = eval_script(&s).unwrap_err();
    assert!(
        err.message.contains("unknown member `request.bogus`"),
        "{err}"
    );
}

#[test]
fn request_footprint_default_derives_rows() {
    let (got, _) = run_both(
        "x = request.footprint(100, 70)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(
        got.iter()
            .all(|v| matches!(v, Value::Footprint(fp) if fp.rows.len() == 100)),
        "default provider must derive a footprint, got {got:?}"
    );
}

#[test]
fn request_security_named_args() {
    let (got, _) = run_both(
        "x = request.security(symbol=\"MSFT\", timeframe=\"W\", expression=\"close\", lookahead=true)\nx\n",
        Arc::new(MockProvider::default()),
    );
    assert!(got[..7].iter().all(|v| f(v) == 1400.0));
    assert_eq!(f(&got[7]), 1550.0);
}

#[test]
fn request_security_unknown_named_arg_errors() {
    let s = parse("x = request.security(symbol=\"MSFT\", bogus=1)\n").unwrap();
    let err = eval_bars_with_options(&s, &chart_bars(), &opts(Arc::new(MockProvider::default())))
        .unwrap_err();
    assert!(err.message.contains("bogus"), "{err}");
}

#[test]
fn headless_request_security_is_na() {
    let s = parse("x = request.security(\"AAPL\", \"D\", \"close\")\nx\n").unwrap();
    let out = eval_script(&s).unwrap();
    assert!(matches!(out, Value::Na));
}
