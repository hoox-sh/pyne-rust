// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 37c: host-provider / record model — `alert`, `log.*`,
//! `footprint.*`, `volume_row.*` and `request.footprint`.
//!
//! Every test runs both engines (interpreter and IR) and compares their
//! values and records. A deterministic mock provider backs the
//! provider-contract tests; the default derivation is tested against the
//! chart bars themselves.

use pyne::eval::{
    eval_bars_full_with_options, Bar, EvalOptions, Footprint, FootprintError, FootprintProvider,
    FootprintRequest, FootprintRow, LogLevel, Value,
};
use pyne::ir::eval_bars_ir_with_timeframe_and_options;
use pyne::parser::parse;
use std::sync::{Arc, Mutex};

fn bars3() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run_both(src: &str, options: &EvalOptions) -> (pyne::eval::EvalOutput, pyne::eval::EvalOutput) {
    let bars = bars3();
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}\n{src}"));
    let vm = eval_bars_full_with_options(&script, &bars, options)
        .unwrap_or_else(|e| panic!("VM failed: {e}\n{src}"));
    let ir = eval_bars_ir_with_timeframe_and_options(&script, &bars, "D", options)
        .unwrap_or_else(|e| panic!("IR failed: {e}\n{src}"));
    assert_eq!(
        format!("{:?}", vm.values),
        format!("{:?}", ir.values),
        "engine value divergence for {src:?}"
    );
    (vm, ir)
}

fn f(v: &Value) -> f64 {
    match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        other => panic!("expected number, got {other:?}"),
    }
}

fn floats(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(items) => items.borrow().iter().map(f).collect(),
        other => panic!("expected array, got {other:?}"),
    }
}

// ─────────────────────────────── alert ───────────────────────────────

#[test]
fn alert_records_events_per_bar_in_both_engines() {
    let (vm, ir) = run_both(
        "alert(\"hello\", alert.freq_all)\nalert(\"bye\")\n",
        &EvalOptions::default(),
    );
    assert_eq!(vm.alert_events, ir.alert_events);
    assert_eq!(vm.alert_events.len(), 6, "2 calls x 3 bars");
    assert_eq!(
        vm.alert_events
            .iter()
            .map(|r| (r.bar, r.message.as_str(), r.freq.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (0, "hello", "all"),
            (0, "bye", "once_per_bar"),
            (1, "hello", "all"),
            (1, "bye", "once_per_bar"),
            (2, "hello", "all"),
            (2, "bye", "once_per_bar"),
        ]
    );
    // `alert` is void: every per-bar value is na.
    assert!(vm.values.iter().all(Value::is_na));
}

#[test]
fn alert_freq_constants_resolve_to_wire_values() {
    let (vm, ir) = run_both(
        "[alert.freq_all, alert.freq_once_per_bar, alert.freq_once_per_bar_close]\n",
        &EvalOptions::default(),
    );
    assert_eq!(format!("{:?}", vm.values), format!("{:?}", ir.values));
    let got: Vec<String> = match &vm.values[0] {
        Value::Array(items) => items.borrow().iter().map(|v| v.to_string()).collect(),
        other => panic!("expected array, got {other:?}"),
    };
    assert_eq!(got, ["all", "once_per_bar", "once_per_bar_close"]);
}

#[test]
fn alert_rejects_unknown_frequency_with_a_span() {
    let bars = bars3();
    let script = parse("alert(\"x\", \"bogus\")\n").unwrap();
    let err = eval_bars_full_with_options(&script, &bars, &EvalOptions::default()).unwrap_err();
    assert!(err.message.contains("alert.freq"), "{err}");
    assert!(err.span.is_some());
    let ir = eval_bars_ir_with_timeframe_and_options(&script, &bars, "D", &EvalOptions::default())
        .unwrap_err();
    assert_eq!(err.message, ir.message);
    assert_eq!(err.span, ir.span);
}

// ──────────────────────────────── log ────────────────────────────────

#[test]
fn log_records_level_message_and_bar_in_both_engines() {
    let (vm, ir) = run_both(
        "log.info(\"i\")\nlog.warning(\"w\")\nlog.error(\"e\")\n",
        &EvalOptions::default(),
    );
    assert_eq!(vm.logs, ir.logs);
    assert_eq!(vm.logs.len(), 9, "3 calls x 3 bars");
    assert_eq!(
        vm.logs
            .iter()
            .map(|r| (r.bar, r.level, r.message.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (0, LogLevel::Info, "i"),
            (0, LogLevel::Warning, "w"),
            (0, LogLevel::Error, "e"),
            (1, LogLevel::Info, "i"),
            (1, LogLevel::Warning, "w"),
            (1, LogLevel::Error, "e"),
            (2, LogLevel::Info, "i"),
            (2, LogLevel::Warning, "w"),
            (2, LogLevel::Error, "e"),
        ]
    );
    assert!(vm.values.iter().all(Value::is_na));
}

#[test]
fn log_rejects_a_non_string_message_with_a_span() {
    let bars = bars3();
    let script = parse("log.info(1)\n").unwrap();
    let err = eval_bars_full_with_options(&script, &bars, &EvalOptions::default()).unwrap_err();
    assert!(err.message.contains("message"), "{err}");
    assert!(err.span.is_some());
    let ir = eval_bars_ir_with_timeframe_and_options(&script, &bars, "D", &EvalOptions::default())
        .unwrap_err();
    assert_eq!(err.message, ir.message);
    assert_eq!(err.span, ir.span);
}

// ─────────────────────────── default footprint ───────────────────────────

#[test]
fn default_footprint_derives_rows_from_each_bars_ohlcv() {
    let (vm, ir) = run_both(
        "fp = request.footprint(4, 70)\n\
         [fp.total_volume(), fp.buy_volume(), fp.sell_volume(), fp.delta(), fp.poc(), fp.vah(), fp.val()]\n",
        &EvalOptions::default(),
    );
    assert_eq!(format!("{:?}", vm.values), format!("{:?}", ir.values));
    let bars = bars3();
    for (i, value) in vm.values.iter().enumerate() {
        let v = floats(value);
        assert_eq!(v.len(), 7);
        let (total, buy, sell, delta, poc, vah, val) = (v[0], v[1], v[2], v[3], v[4], v[5], v[6]);
        assert!((total - bars[i].volume).abs() < 1e-6, "bar {i}: {total}");
        assert!((buy + sell - total).abs() < 1e-6, "bar {i}");
        assert!((delta - (buy - sell)).abs() < 1e-6, "bar {i}");
        assert!(poc >= bars[i].low && poc <= bars[i].high, "bar {i}: {poc}");
        assert!(vah >= val, "bar {i}: vah={vah} val={val}");
        assert!(vah <= bars[i].high + 1e-9 && val >= bars[i].low - 1e-9);
    }
}

#[test]
fn footprint_rows_expose_the_volume_row_methods() {
    let (vm, ir) = run_both(
        "rows = request.footprint(4, 70).rows()\n\
         [rows[0].up_price(), rows[0].down_price(), rows[0].buy_volume(), rows[0].sell_volume(), rows[0].total_volume(), rows[0].delta(), rows[0].has_buy_imbalance(), rows[0].has_sell_imbalance()]\n",
        &EvalOptions::default(),
    );
    assert_eq!(format!("{:?}", vm.values), format!("{:?}", ir.values));
    for value in &vm.values {
        let Value::Array(items) = value else {
            panic!("expected array, got {value:?}");
        };
        let items = items.borrow();
        assert_eq!(items.len(), 8);
        let up = f(&items[0]);
        let down = f(&items[1]);
        let buy = f(&items[2]);
        let sell = f(&items[3]);
        assert!(up > down);
        assert!((f(&items[4]) - (buy + sell)).abs() < 1e-9);
        assert!((f(&items[5]) - (buy - sell)).abs() < 1e-9);
        assert!(matches!(items[6], Value::Bool(_)));
        assert!(matches!(items[7], Value::Bool(_)));
    }
}

#[test]
fn footprint_get_row_by_price_finds_the_covering_row() {
    let (vm, ir) = run_both(
        "fp = request.footprint(4, 70)\n\
         fp.get_row_by_price(close).total_volume()\n",
        &EvalOptions::default(),
    );
    assert_eq!(format!("{:?}", vm.values), format!("{:?}", ir.values));
    for value in &vm.values {
        assert!(f(value) > 0.0);
    }
    // A price outside the bar's range is na.
    let (vm, _) = run_both(
        "fp = request.footprint(4, 70)\n\
         fp.get_row_by_price(high + 1000)\n",
        &EvalOptions::default(),
    );
    assert!(vm.values.iter().all(Value::is_na));
}

#[test]
fn footprint_static_namespace_spellings_match_the_methods() {
    let (vm, ir) = run_both(
        "fp = request.footprint(2, 70)\n\
         rows = fp.rows()\n\
         [footprint.poc(fp), footprint.total_volume(fp), volume_row.buy_volume(rows[0])]\n",
        &EvalOptions::default(),
    );
    assert_eq!(format!("{:?}", vm.values), format!("{:?}", ir.values));
    for value in &vm.values {
        let v = floats(value);
        assert_eq!(v.len(), 3);
        assert!(v[0] > 0.0);
        assert!(v[1] > 0.0);
        assert!(v[2] >= 0.0);
    }
}

#[test]
fn request_footprint_rejects_bad_arguments_with_spans() {
    let bars = bars3();
    for src in [
        "request.footprint(0, 70)\n",
        "request.footprint(na, 70)\n",
        "request.footprint(4, 101)\n",
        "request.footprint(4, 70, 0)\n",
    ] {
        let script = parse(src).unwrap();
        let err = match eval_bars_full_with_options(&script, &bars, &EvalOptions::default()) {
            Ok(_) => panic!("expected an error for {src:?}"),
            Err(e) => e,
        };
        assert!(err.span.is_some(), "{src:?}: {err}");
        let ir =
            eval_bars_ir_with_timeframe_and_options(&script, &bars, "D", &EvalOptions::default())
                .unwrap_err();
        assert_eq!(err.message, ir.message, "{src:?}");
        assert_eq!(err.span, ir.span, "{src:?}");
    }
}

#[test]
fn request_footprint_rejects_oversized_num_ticks_with_a_span() {
    let bars = bars3();
    for src in [
        "request.footprint(1e19, 70)\n",
        "request.footprint(10000000000, 70)\n",
        "request.footprint(1001, 70)\n",
    ] {
        let script = parse(src).unwrap();
        let err = match eval_bars_full_with_options(&script, &bars, &EvalOptions::default()) {
            Ok(_) => panic!("expected an error for {src:?}"),
            Err(e) => e,
        };
        assert!(err.message.contains("at most 1000"), "{src:?}: {err}");
        assert!(err.span.is_some(), "{src:?}: {err}");
        let ir =
            eval_bars_ir_with_timeframe_and_options(&script, &bars, "D", &EvalOptions::default())
                .unwrap_err();
        assert_eq!(err.message, ir.message, "{src:?}");
        assert_eq!(err.span, ir.span, "{src:?}");
    }
}

#[test]
fn request_footprint_string_slot2_is_a_spanned_error_not_a_symbol() {
    let bars = bars3();
    for src in [
        "request.footprint(2, 70, \"150\")\n",
        "request.footprint(2, 70, imbalance_percent=\"150\")\n",
    ] {
        let script = parse(src).unwrap();
        let err = match eval_bars_full_with_options(&script, &bars, &EvalOptions::default()) {
            Ok(_) => panic!("expected an error for {src:?}"),
            Err(e) => e,
        };
        assert!(err.message.contains("imbalance_percent"), "{src:?}: {err}");
        assert!(err.span.is_some(), "{src:?}: {err}");
        let ir =
            eval_bars_ir_with_timeframe_and_options(&script, &bars, "D", &EvalOptions::default())
                .unwrap_err();
        assert_eq!(err.message, ir.message, "{src:?}");
        assert_eq!(err.span, ir.span, "{src:?}");
    }
}

#[test]
fn request_footprint_positional_symbol_still_works() {
    let (vm, ir) = run_both(
        "request.footprint(2, 70, 300, \"AAPL\")\n",
        &EvalOptions::default(),
    );
    assert!(vm.values.iter().all(|v| !matches!(v, Value::Na)));
    assert!(ir.values.iter().all(|v| !matches!(v, Value::Na)));
    assert_eq!(format!("{:?}", vm.values), format!("{:?}", ir.values));
}

// ─────────────────────────── provider contract ───────────────────────────

#[derive(Debug)]
struct MockFootprintProvider {
    calls: Mutex<usize>,
}

impl MockFootprintProvider {
    fn new() -> Self {
        Self {
            calls: Mutex::new(0),
        }
    }
}

impl FootprintProvider for MockFootprintProvider {
    fn footprint_series(
        &self,
        request: &FootprintRequest,
        bars: &[Bar],
    ) -> Result<Vec<Option<Footprint>>, FootprintError> {
        *self.calls.lock().unwrap() += 1;
        Ok(bars
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let price = 100.0 + i as f64;
                let row = FootprintRow {
                    price,
                    up_price: price + 0.5,
                    down_price: price - 0.5,
                    buy_volume: 10.0,
                    sell_volume: 1.0,
                    imbalance_percent: request.imbalance_percent,
                };
                Some(Footprint::from_rows(
                    "MOCK",
                    vec![row],
                    request.va_percentage,
                    request.imbalance_percent,
                ))
            })
            .collect())
    }
}

#[test]
fn request_footprint_is_provider_backed_and_cached() {
    let provider = Arc::new(MockFootprintProvider::new());
    let options = EvalOptions::default().with_footprint_provider(provider.clone());
    let (vm, ir) = run_both(
        "x = request.footprint(1, 100)\n[x.poc(), x.total_volume(), x.rows()[0].has_buy_imbalance()]\n",
        &options,
    );
    // The provider is asked once per engine, then the series is cached.
    assert_eq!(*provider.calls.lock().unwrap(), 2);
    let mut poc = Vec::new();
    for value in &vm.values {
        let Value::Array(items) = value else {
            panic!("expected array, got {value:?}");
        };
        let items = items.borrow();
        poc.push(f(&items[0]));
        assert!((f(&items[1]) - 11.0).abs() < 1e-9);
        assert_eq!(items[2], Value::Bool(true));
    }
    assert_eq!(poc, [100.0, 101.0, 102.0]);
    assert_eq!(format!("{:?}", vm.values), format!("{:?}", ir.values));
}

#[test]
fn request_footprint_provider_refusal_is_na() {
    #[derive(Debug)]
    struct Refusing;
    impl FootprintProvider for Refusing {
        fn footprint_series(
            &self,
            _request: &FootprintRequest,
            _bars: &[Bar],
        ) -> Result<Vec<Option<Footprint>>, FootprintError> {
            Err(FootprintError::Unavailable("no order flow".into()))
        }
    }
    let options = EvalOptions::default().with_footprint_provider(Arc::new(Refusing));
    let (vm, ir) = run_both("request.footprint(2, 70)\n", &options);
    assert!(vm.values.iter().all(Value::is_na));
    assert!(ir.values.iter().all(Value::is_na));
}

#[test]
fn footprint_value_display_and_type_are_stable() {
    let (vm, _) = run_both("request.footprint(2, 70)\n", &EvalOptions::default());
    match &vm.values[0] {
        Value::Footprint(fp) => {
            assert_eq!(fp.rows.len(), 2);
            assert_eq!(fp.symbol, "AAPL");
        }
        other => panic!("expected footprint, got {other:?}"),
    }
}
