// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `pyne-bench` — generic, baseline-agnostic benchmark harness for the pyne engine.
//!
//! The harness runs a corpus of `.pine` files against a bar series and reports
//! per-script timings. Timing is gated on parity: when `--baseline-cmd` is
//! given, the baseline is run first (same script, same bars) and its per-bar
//! values are compared against ours **before** any timing is produced. On any
//! mismatch (or baseline failure) the harness prints the first divergent bar,
//! exits non-zero, and emits **no timing numbers anywhere** (JSON or table).
//!
//! ## Usage
//!
//! ```text
//! pyne-bench [OPTIONS]
//! pyne-bench emit --script <file.pine> [--bars FILE | --bars-synth N] [--backend interpreter|ir]
//! ```
//!
//! Options (bench mode):
//!
//! ```text
//!   --corpus <dir>           Directory of `.pine` files (flat, non-recursive,
//!                            processed in sorted order). Required.
//!   --bars <file>            Bars as JSON or CSV (see below). Mutually exclusive
//!                            with --bars-synth.
//!   --bars-synth <N>         Deterministic synthetic N bars (default: 500).
//!                            Same generator as the perf harness: a sine-ish
//!                            close, derived OHLC, time = 1_700_000_000 + 86400*i.
//!   --backend <name>         `interpreter` (default) or `ir`.
//!   --repeat <N>             Timed iterations per script; the median is
//!                            reported (default 5).
//!   --warmup <N>             Untimed warmup runs per script (default 1).
//!   --tol <f>                Per-bar parity tolerance (default 0.0 = exact f64
//!                            equality). With tol > 0, |a-b| <= tol passes.
//!                            NaN/null always matches NaN/null.
//!   --baseline-cmd "<cmd>"   Optional opaque baseline command. Invoked per
//!                            script as `<cmd> --script <file> --bars <file>`
//!                            (via `sh -c`, paths single-quote escaped). It must
//!                            print `{"values":[...]}` on stdout: one JSON value
//!                            per bar, `null` encodes Pine `na`. A non-zero exit,
//!                            a timeout (see --baseline-timeout), or invalid
//!                            JSON counts as a baseline error and also gates
//!                            timing off.
//!   --baseline-timeout <s>   Seconds before the baseline is killed (default 60).
//!   --library-path <dir>     Add a search path for imported libraries
//!                            (repeatable). `import ns/name/version` resolves
//!                            `<dir>/ns/name/<version>.pine`; first match wins.
//!                            No network, no registry.
//!   --json <path|->          Also write the machine-readable report to <path>;
//!                            `-` writes it to stdout (human table goes to stderr).
//!   --allow-debug            Allow timing in a debug build. Without it, debug
//!                            builds run the parity check but refuse to emit
//!                            timing numbers (exit code 2). Release builds ignore
//!                            this flag.
//!   -h, --help               Show this help.
//!   --version                Show version.
//! ```
//!
//! `emit` prints `{"values":[...]}` for one script — the exact wire format a
//! baseline consumes. It exists so a baseline stub can echo this engine's
//! output for end-to-end testing of the harness itself.
//!
//! ## Bars file formats
//!
//! JSON: an array of objects with keys `open high low close volume time`
//! (`time` in epoch seconds; integer or float).
//! CSV: a header line containing `open,high,low,close,volume,time` (any order,
//! extra columns ignored), then one row per bar.
//!
//! ## Timing methodology
//!
//! Each timed run is a full end-to-end pass: read nothing, parse source, run
//! the bar loop. `cold ms` is the first such run per script (measured before
//! warmup). The median of `--repeat` runs follows after `--warmup` untimed
//! runs. `us/bar` = median / bar count. `total_ms` sums the per-script medians
//! over the scripts that were timed. Peak RSS comes from /proc/self/status
//! `VmHWM` when available (Linux), otherwise `null`.
//!
//! Timing numbers from a debug build are meaningless and are refused unless
//! `--allow-debug` is passed; use `cargo build --release` /
//! `cargo run --release --bin pyne-bench` for real measurements.
//!
//! ## Exit codes
//!
//!   0 — every script ok; if a baseline was given, all parity checks passed.
//!   1 — at least one script failed (read/parse/eval/parity/baseline). Timings
//!       for healthy scripts are still reported unless the parity gate failed,
//!       in which case NO timings are emitted at all.
//!   2 — harness error: bad arguments, unreadable corpus/bars, unwritable
//!       --json path, or timing requested from a debug build without
//!       --allow-debug.
//!
//! No network access. The baseline command is opaque; no competitor is named
//! anywhere in this tool, its output, or this file's docs.

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use pyne::eval::{eval_bars_full_with_options, Bar, EvalOptions, Value};
use pyne::parser::parse;

// ============================================================ shared bars/json

#[path = "../bars.rs"]
mod bars;

use bars::json::Json;
use bars::{parse_bars_csv, parse_bars_json, synth_bars, value_to_json, CsvMode};

fn obj(pairs: Vec<(&str, Json)>) -> Json {
    Json::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}

// ============================================================ bars

#[derive(Clone)]
struct BarsSource {
    bars: Vec<Bar>,
    /// "synthetic" or "file"
    source: &'static str,
    /// Present when loaded from a file (path as passed).
    path: Option<String>,
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn load_bars(path: Option<&Path>, synth: Option<usize>) -> Result<BarsSource, String> {
    match (path, synth) {
        (Some(p), None) => {
            let text = std::fs::read_to_string(p)
                .map_err(|e| format!("cannot read bars file {}: {e}", p.display()))?;
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let bars = if ext == "csv" {
                parse_bars_csv(&text, CsvMode::Lenient)?
            } else {
                parse_bars_json(&text, CsvMode::Lenient)?
            };
            if bars.is_empty() {
                return Err(format!("{}: no bars", p.display()));
            }
            Ok(BarsSource {
                bars,
                source: "file",
                path: Some(p.display().to_string()),
            })
        }
        (None, n) => {
            let n = n.unwrap_or(500);
            if n == 0 {
                return Err("--bars-synth must be at least 1".to_string());
            }
            Ok(BarsSource {
                bars: synth_bars(n),
                source: "synthetic",
                path: None,
            })
        }
        (Some(_), Some(_)) => Err("pass only one of --bars and --bars-synth".to_string()),
    }
}

/// Write the bars to a temp JSON file for the baseline command; removes the
/// file on drop.
struct TempBars(PathBuf);

impl Drop for TempBars {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn write_temp_bars(bars: &[Bar]) -> std::io::Result<TempBars> {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("pyne-bench-bars-{}-{n}.json", std::process::id()));
    let mut s = String::from("[");
    for (i, b) in bars.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let _ = write!(
            s,
            "{{\"open\":{},\"high\":{},\"low\":{},\"close\":{},\"volume\":{},\"time\":{}}}",
            b.open, b.high, b.low, b.close, b.volume, b.time
        );
    }
    s.push(']');
    std::fs::write(&path, s)?;
    Ok(TempBars(path))
}

// ============================================================ engine

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    Interpreter,
    Ir,
}

impl Backend {
    fn as_str(self) -> &'static str {
        match self {
            Backend::Interpreter => "interpreter",
            Backend::Ir => "ir",
        }
    }
}

enum EngineError {
    Parse(String),
    Run(String),
}

/// One full end-to-end pass: parse, then run the bar loop. Any panic is
/// caught and reported as an error so one bad script cannot abort the run.
fn run_once(
    backend: Backend,
    src: &str,
    bars: &[Bar],
    options: &EvalOptions,
) -> Result<Vec<Value>, EngineError> {
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse(src)));
    let script = match parsed {
        Ok(Ok(script)) => script,
        Ok(Err(e)) => return Err(EngineError::Parse(e.to_string())),
        Err(_) => return Err(EngineError::Parse("panic in parser".to_string())),
    };
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match backend {
        Backend::Interpreter => eval_bars_full_with_options(&script, bars, options)
            .map(|o| o.values)
            .map_err(|e| e.to_string()),
        Backend::Ir => pyne::ir::eval_bars_ir_with_options(&script, bars, options)
            .map(|o| o.values)
            .map_err(|e| e.to_string()),
    }));
    match out {
        Ok(Ok(values)) => Ok(values),
        Ok(Err(e)) => Err(EngineError::Run(e)),
        Err(_) => Err(EngineError::Run("panic in engine".to_string())),
    }
}

// ============================================================ parity

fn float_eq(a: f64, b: f64, tol: f64) -> bool {
    if tol == 0.0 {
        a == b
    } else {
        (a - b).abs() <= tol
    }
}

fn json_eq(a: &Json, b: &Json, tol: f64) -> bool {
    match (a, b) {
        (Json::Null, Json::Null) => true,
        (Json::Bool(x), Json::Bool(y)) => x == y,
        (Json::Int(x), Json::Int(y)) => {
            if tol == 0.0 {
                x == y
            } else {
                float_eq(*x as f64, *y as f64, tol)
            }
        }
        (Json::Int(x), Json::Float(y)) | (Json::Float(y), Json::Int(x)) => {
            float_eq(*x as f64, *y, tol)
        }
        (Json::Float(x), Json::Float(y)) => float_eq(*x, *y, tol),
        (Json::Str(x), Json::Str(y)) => x == y,
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(u, v)| json_eq(u, v, tol))
        }
        _ => false,
    }
}

struct Divergence {
    bar: usize,
    ours: Option<Json>,
    theirs: Option<Json>,
}

fn first_divergence(ours: &[Json], theirs: &[Json], tol: f64) -> Option<Divergence> {
    let n = ours.len().max(theirs.len());
    for i in 0..n {
        match (ours.get(i), theirs.get(i)) {
            (Some(a), Some(b)) => {
                if !json_eq(a, b, tol) {
                    return Some(Divergence {
                        bar: i,
                        ours: Some(a.clone()),
                        theirs: Some(b.clone()),
                    });
                }
            }
            (Some(a), None) => {
                return Some(Divergence {
                    bar: i,
                    ours: Some(a.clone()),
                    theirs: None,
                })
            }
            (None, Some(b)) => {
                return Some(Divergence {
                    bar: i,
                    ours: None,
                    theirs: Some(b.clone()),
                })
            }
            (None, None) => unreachable!(),
        }
    }
    None
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Run the baseline command for one script. Returns its raw stdout.
///
/// stdout and stderr are drained on dedicated reader threads while the child
/// runs: a baseline whose output exceeds the OS pipe buffer (~64 KiB) would
/// otherwise block on write while this function blocks in `try_wait`, and the
/// child would be killed by the timeout despite being healthy. Reading eagerly
/// keeps large one-value-per-bar baselines (tens of thousands of bars) working.
fn run_baseline(
    cmd: &str,
    script: &Path,
    bars_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let full = format!(
        "{cmd} --script {} --bars {}",
        sh_quote(&script.to_string_lossy()),
        sh_quote(&bars_path.to_string_lossy())
    );
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(&full)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn baseline `{cmd}`: {e}"))?;
    let spawn_fail = |child: &mut std::process::Child, which: &str| -> String {
        let _ = child.kill();
        let _ = child.wait();
        format!("baseline {which} pipe missing after spawn")
    };
    let mut pipe_out = match child.stdout.take() {
        Some(p) => p,
        None => return Err(spawn_fail(&mut child, "stdout")),
    };
    let mut pipe_err = match child.stderr.take() {
        Some(p) => p,
        None => return Err(spawn_fail(&mut child, "stderr")),
    };
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe_out.read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe_err.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(format!("failed to wait on baseline: {e}"));
            }
        }
    };
    // The child has exited (or been killed); the reader threads see EOF and finish.
    let stdout_bytes = out_handle.join().unwrap_or_default();
    let stderr_bytes = err_handle.join().unwrap_or_default();
    let status = match status {
        Some(s) => s,
        None => return Err(format!("baseline timed out after {}s", timeout.as_secs())),
    };
    let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
    let stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    if status.success() {
        Ok(stdout)
    } else {
        let tail: String = stderr.chars().take(300).collect();
        Err(format!(
            "baseline exited with {status}{}",
            if tail.trim().is_empty() {
                String::new()
            } else {
                format!(": {}", tail.trim())
            }
        ))
    }
}

/// Parse the baseline stdout: `{"values":[...]}`.
fn parse_baseline_output(stdout: &str) -> Result<Vec<Json>, String> {
    let v =
        bars::json::parse(stdout).map_err(|e| format!("baseline stdout is not valid JSON: {e}"))?;
    let values = v
        .get("values")
        .ok_or_else(|| "baseline JSON has no `values` key".to_string())?;
    values
        .as_array()
        .map(|a| a.to_vec())
        .ok_or_else(|| "baseline `values` is not an array".to_string())
}

// ============================================================ report

struct ScriptReport {
    name: String,
    status: &'static str,
    error: Option<String>,
    /// pass / skipped / mismatch / error — rendered in JSON.
    parity: ParityOutcome,
    cold_ms: Option<f64>,
    median_ms: Option<f64>,
    us_per_bar: Option<f64>,
}

enum ParityOutcome {
    Pass,
    Skipped(&'static str),
    Mismatch {
        bar: usize,
        ours: Option<Json>,
        theirs: Option<Json>,
    },
    Error(String),
}

fn parity_json(p: &ParityOutcome) -> Json {
    match p {
        ParityOutcome::Pass => obj(vec![("status", s("pass"))]),
        ParityOutcome::Skipped(reason) => {
            obj(vec![("status", s("skipped")), ("reason", s(reason))])
        }
        ParityOutcome::Mismatch { bar, ours, theirs } => obj(vec![
            ("status", s("mismatch")),
            ("first_divergent_bar", Json::Int(*bar as i64)),
            (
                "ours",
                ours.clone().unwrap_or(Json::Str("<missing>".into())),
            ),
            (
                "baseline",
                theirs.clone().unwrap_or(Json::Str("<missing>".into())),
            ),
        ]),
        ParityOutcome::Error(msg) => obj(vec![("status", s("error")), ("message", s(msg))]),
    }
}

fn script_json(r: &ScriptReport, repeat: usize, warmup: usize) -> Json {
    let timing = match (r.cold_ms, r.median_ms) {
        (Some(cold), Some(med)) => obj(vec![
            ("cold_ms", Json::Float(cold)),
            ("median_ms", Json::Float(med)),
            ("us_per_bar", Json::Float(r.us_per_bar.unwrap_or(0.0))),
            ("repeat", Json::Int(repeat as i64)),
            ("warmup", Json::Int(warmup as i64)),
        ]),
        _ => Json::Null,
    };
    obj(vec![
        ("script", s(&r.name)),
        ("status", s(r.status)),
        (
            "error",
            r.error.as_ref().map(|e| s(e)).unwrap_or(Json::Null),
        ),
        ("parity", parity_json(&r.parity)),
        ("timing", timing),
    ])
}

fn peak_rss_mb() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: f64 = rest.trim().trim_end_matches("kB").trim().parse().ok()?;
            return Some(kb / 1024.0);
        }
    }
    None
}

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = xs.len();
    if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    }
}

// ============================================================ CLI

const HELP: &str = "\
pyne-bench — generic benchmark harness for the pyne engine (parity before timing).

USAGE:
    pyne-bench [--corpus <dir>] [options]
    pyne-bench emit --script <file.pine> [--bars FILE | --bars-synth N] [--backend B]

OPTIONS:
    --corpus <dir>           Directory of .pine files (flat, sorted; required)
    --bars <file>            Bars as JSON ([{\"open\":..,\"high\":..,\"low\":..,\"close\":..,\"volume\":..,\"time\":..}])
                             or CSV with header open,high,low,close,volume,time
    --bars-synth <N>         Deterministic synthetic bars (default 500)
    --backend <name>         interpreter (default) | ir
    --repeat <N>             Timed iterations per script; median reported (default 5)
    --warmup <N>             Untimed warmup runs per script (default 1)
    --tol <f>                Parity tolerance per bar (default 0.0 = exact f64 equality)
    --baseline-cmd \"<cmd>\"  Opaque baseline command; invoked as `<cmd> --script S --bars B`.
                             Must print {\"values\":[...]} (one JSON value per bar, null = na).
                             A non-zero exit, timeout, or invalid JSON fails parity.
    --baseline-timeout <s>   Baseline timeout in seconds (default 60)
    --library-path <dir>     Add a library search path (repeatable). Imports resolve as
                             <dir>/<namespace>/<name>/<version>.pine; first match wins.
                             No network, no registry.
    --json <path|->          Write the JSON report to <path> ('-' = stdout; table moves to stderr)
    --allow-debug            Permit timing in a debug build (otherwise exit 2 without timings)
    -h, --help               Show this help
    --version                Show version

EXIT CODES:
    0  all scripts ok (and parity passed if a baseline was given)
    1  at least one script failed (read/parse/eval/parity/baseline); timings
       are withheld entirely when the parity gate fails
    2  harness error (bad args, unreadable inputs, debug build without --allow-debug)

No network access. The baseline command is opaque; only its contract above is relied on.
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Bench,
    Emit,
}

struct Config {
    mode: Mode,
    corpus: Option<PathBuf>,
    script: Option<PathBuf>,
    bars_file: Option<PathBuf>,
    bars_synth: Option<usize>,
    backend: Backend,
    repeat: usize,
    warmup: usize,
    tol: f64,
    baseline_cmd: Option<String>,
    baseline_timeout: Duration,
    library_paths: Vec<PathBuf>,
    json_out: Option<String>,
    allow_debug: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: Mode::Bench,
            corpus: None,
            script: None,
            bars_file: None,
            bars_synth: None,
            backend: Backend::Interpreter,
            repeat: 5,
            warmup: 1,
            tol: 0.0,
            baseline_cmd: None,
            baseline_timeout: Duration::from_secs(60),
            library_paths: Vec::new(),
            json_out: None,
            allow_debug: false,
        }
    }
}

fn parse_args(args: &[String]) -> Result<Config, String> {
    let mut cfg = Config::default();
    let mut idx = 0usize;
    if let Some(first) = args.first() {
        match first.as_str() {
            "emit" => {
                cfg.mode = Mode::Emit;
                idx = 1;
            }
            "-h" | "--help" | "help" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            "-V" | "--version" | "version" => {
                println!("pyne-bench {VERSION}");
                std::process::exit(0);
            }
            s if !s.starts_with('-') => {
                return Err(format!("unexpected argument `{s}` (did you mean `emit`?)"))
            }
            _ => {}
        }
    }
    while idx < args.len() {
        let arg = &args[idx];
        idx += 1;
        let (key, inline_val) = match arg.split_once('=') {
            Some((k, v)) => (k.to_string(), Some(v.to_string())),
            None => (arg.clone(), None),
        };
        let mut take = |what: &str| -> Result<String, String> {
            match inline_val.clone() {
                Some(v) => Ok(v),
                None => {
                    let v = args.get(idx).cloned();
                    match v {
                        Some(v) => {
                            idx += 1;
                            Ok(v)
                        }
                        None => Err(format!("missing value for {what}")),
                    }
                }
            }
        };
        match key.as_str() {
            "--corpus" => cfg.corpus = Some(PathBuf::from(take("--corpus")?)),
            "--script" => cfg.script = Some(PathBuf::from(take("--script")?)),
            "--bars" => cfg.bars_file = Some(PathBuf::from(take("--bars")?)),
            "--bars-synth" => {
                cfg.bars_synth = Some(
                    take("--bars-synth")?
                        .parse()
                        .map_err(|_| "--bars-synth must be a positive integer".to_string())?,
                )
            }
            "--backend" => {
                cfg.backend = match take("--backend")?.as_str() {
                    "interpreter" => Backend::Interpreter,
                    "ir" => Backend::Ir,
                    other => return Err(format!("unknown backend `{other}` (interpreter|ir)")),
                }
            }
            "--repeat" => {
                cfg.repeat = take("--repeat")?
                    .parse()
                    .ok()
                    .filter(|&n| n >= 1)
                    .ok_or_else(|| "--repeat must be a positive integer".to_string())?
            }
            "--warmup" => {
                cfg.warmup = take("--warmup")?
                    .parse()
                    .map_err(|_| "--warmup must be a non-negative integer".to_string())?
            }
            "--tol" => {
                let t: f64 = take("--tol")?
                    .parse()
                    .map_err(|_| "--tol must be a number".to_string())?;
                if !(t.is_finite() && t >= 0.0) {
                    return Err("--tol must be finite and >= 0".to_string());
                }
                cfg.tol = t;
            }
            "--baseline-cmd" => cfg.baseline_cmd = Some(take("--baseline-cmd")?),
            "--baseline-timeout" => {
                let secs: u64 = take("--baseline-timeout")?
                    .parse()
                    .map_err(|_| "--baseline-timeout must be a positive integer".to_string())?;
                if secs == 0 {
                    return Err("--baseline-timeout must be >= 1".to_string());
                }
                cfg.baseline_timeout = Duration::from_secs(secs);
            }
            "--library-path" => cfg
                .library_paths
                .push(PathBuf::from(take("--library-path")?)),
            "--json" => cfg.json_out = Some(take("--json")?),
            "--allow-debug" => cfg.allow_debug = true,
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    Ok(cfg)
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn collect_corpus(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read corpus dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read entry in {}: {e}", dir.display()))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_pine = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("pine"))
            .unwrap_or(false);
        if is_pine {
            files.push(path);
        }
    }
    files.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
    if files.is_empty() {
        return Err(format!("no .pine files in {}", dir.display()));
    }
    Ok(files)
}

fn run_emit(cfg: &Config) -> i32 {
    let script = match &cfg.script {
        Some(s) => s.clone(),
        None => {
            eprintln!("emit: --script is required");
            return 2;
        }
    };
    let src = match std::fs::read_to_string(&script) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("emit: cannot read {}: {e}", script.display());
            return 2;
        }
    };
    let bars = match load_bars(cfg.bars_file.as_deref(), cfg.bars_synth) {
        Ok(b) => b.bars,
        Err(e) => {
            eprintln!("emit: {e}");
            return 2;
        }
    };
    let options = EvalOptions::with_library_paths(cfg.library_paths.clone());
    match run_once(cfg.backend, &src, &bars, &options) {
        Ok(values) => {
            let arr = Json::Array(values.iter().map(value_to_json).collect());
            println!("{}", obj(vec![("values", arr)]).to_compact());
            0
        }
        Err(EngineError::Parse(e)) | Err(EngineError::Run(e)) => {
            eprintln!("emit: {e}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = match parse_args(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pyne-bench: {e}\ntry --help");
            std::process::exit(2);
        }
    };
    let code = match cfg.mode {
        Mode::Emit => run_emit(&cfg),
        Mode::Bench => run_bench(&cfg),
    };
    std::process::exit(code);
}

fn run_bench(cfg: &Config) -> i32 {
    let corpus = match &cfg.corpus {
        Some(c) => c.clone(),
        None => {
            eprintln!("pyne-bench: --corpus <dir> is required (see --help)");
            return 2;
        }
    };
    let files = match collect_corpus(&corpus) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("pyne-bench: {e}");
            return 2;
        }
    };
    let bars_src = match load_bars(cfg.bars_file.as_deref(), cfg.bars_synth) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("pyne-bench: {e}");
            return 2;
        }
    };
    let bars = &bars_src.bars;
    let eval_options = EvalOptions::with_library_paths(cfg.library_paths.clone());
    let bars_desc = match bars_src.source {
        "synthetic" => format!("synthetic({})", bars.len()),
        _ => format!(
            "file({}, {} bars)",
            bars_src.path.as_deref().unwrap_or("?"),
            bars.len()
        ),
    };

    // Bars materialized for the baseline: reuse the file when the user
    // provided one; otherwise write a temp file that lives until the end of
    // this function (deleted on drop).
    let temp_bars: Option<TempBars> = if cfg.baseline_cmd.is_some() && bars_src.path.is_none() {
        match write_temp_bars(bars) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("pyne-bench: cannot write temp bars file: {e}");
                return 2;
            }
        }
    } else {
        None
    };
    let bars_for_baseline: Option<PathBuf> = match &bars_src.path {
        Some(p) => Some(PathBuf::from(p)),
        None => temp_bars.as_ref().map(|t| t.0.clone()),
    };

    // ---- Phase A+B: correctness (parse/eval + parity), once per script.
    let mut reports: Vec<ScriptReport> = Vec::with_capacity(files.len());
    let mut gate_failed = false;
    for path in &files {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let src = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                reports.push(ScriptReport {
                    name,
                    status: "read_error",
                    error: Some(e.to_string()),
                    parity: ParityOutcome::Skipped("unreadable script"),
                    cold_ms: None,
                    median_ms: None,
                    us_per_bar: None,
                });
                continue;
            }
        };
        let t0 = Instant::now();
        let outcome = run_once(cfg.backend, &src, bars, &eval_options);
        let cold_ms = t0.elapsed().as_secs_f64() * 1e3;
        match outcome {
            Err(EngineError::Parse(e)) => reports.push(ScriptReport {
                name,
                status: "parse_error",
                error: Some(e),
                parity: ParityOutcome::Skipped("script failed to parse"),
                cold_ms: None,
                median_ms: None,
                us_per_bar: None,
            }),
            Err(EngineError::Run(e)) => reports.push(ScriptReport {
                name,
                status: "eval_error",
                error: Some(e),
                parity: ParityOutcome::Skipped("script failed to evaluate"),
                cold_ms: None,
                median_ms: None,
                us_per_bar: None,
            }),
            Ok(values) => {
                let mut report = ScriptReport {
                    name: name.clone(),
                    status: "ok",
                    error: None,
                    parity: ParityOutcome::Skipped("no baseline configured"),
                    cold_ms: Some(cold_ms),
                    median_ms: None,
                    us_per_bar: None,
                };
                if let (Some(cmd), Some(bars_path)) = (&cfg.baseline_cmd, &bars_for_baseline) {
                    report.parity = check_parity(cmd, path, bars_path, &values, cfg, &name);
                    match report.parity {
                        ParityOutcome::Mismatch {
                            bar,
                            ref ours,
                            ref theirs,
                        } => {
                            gate_failed = true;
                            report.status = "parity_mismatch";
                            eprintln!(
                                "parity mismatch in {name}: first divergent bar {bar} (ours={}, baseline={})",
                                ours.as_ref().map(Json::to_compact).unwrap_or_else(|| "<missing>".into()),
                                theirs.as_ref().map(Json::to_compact).unwrap_or_else(|| "<missing>".into()),
                            );
                        }
                        ParityOutcome::Error(ref msg) => {
                            gate_failed = true;
                            report.status = "baseline_error";
                            report.error = Some(msg.clone());
                            eprintln!("baseline error for {name}: {msg}");
                        }
                        ParityOutcome::Pass | ParityOutcome::Skipped(_) => {}
                    }
                }
                reports.push(report);
            }
        }
    }

    // ---- Phase C: timing (only when the parity gate passed and the build allows it).
    let build_kind = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let debug_refused = cfg!(debug_assertions) && !cfg.allow_debug;
    let timings_allowed = !gate_failed && !debug_refused;
    if timings_allowed {
        for i in 0..reports.len() {
            if reports[i].status != "ok" {
                continue;
            }
            let path = files[i].clone();
            let src = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(_) => continue,
            };
            for _ in 0..cfg.warmup {
                let _ = run_once(cfg.backend, &src, bars, &eval_options);
            }
            let mut samples = Vec::with_capacity(cfg.repeat);
            for _ in 0..cfg.repeat {
                let t = Instant::now();
                let _ = run_once(cfg.backend, &src, bars, &eval_options);
                samples.push(t.elapsed().as_secs_f64() * 1e3);
            }
            let med = median(samples);
            reports[i].median_ms = Some(med);
            reports[i].us_per_bar = Some(med * 1e3 / bars.len() as f64);
        }
    }

    // ---- Report
    // `timings_emitted` is true only when at least one script was actually
    // timed; an all-failed corpus reports timings as not emitted.
    let any_timed = reports.iter().any(|r| r.median_ms.is_some());
    let timings_emitted = timings_allowed && any_timed;
    // f64::sum over the empty iterator yields -0.0; normalize to +0.0.
    let total_ms: f64 = reports.iter().filter_map(|r| r.median_ms).sum::<f64>() + 0.0;
    let n_ok = reports.iter().filter(|r| r.status == "ok").count();
    let n_failed = reports.len() - n_ok;
    let n_parity_failed = reports
        .iter()
        .filter(|r| {
            matches!(
                r.parity,
                ParityOutcome::Mismatch { .. } | ParityOutcome::Error(_)
            )
        })
        .count();
    let peak_rss = peak_rss_mb();

    let script_json: Vec<Json> = reports
        .iter()
        .map(|r| script_json(r, cfg.repeat, cfg.warmup))
        .collect();
    let report = obj(vec![
        ("tool", s("pyne-bench")),
        ("version", s(VERSION)),
        ("build", s(build_kind)),
        ("backend", s(cfg.backend.as_str())),
        (
            "bars",
            obj(vec![
                ("source", s(bars_src.source)),
                (
                    "path",
                    bars_src.path.as_ref().map(|p| s(p)).unwrap_or(Json::Null),
                ),
                ("count", Json::Int(bars.len() as i64)),
            ]),
        ),
        ("tolerance", Json::Float(cfg.tol)),
        (
            "baseline",
            match &cfg.baseline_cmd {
                Some(cmd) => obj(vec![
                    ("configured", Json::Bool(true)),
                    ("command", s(cmd)),
                    (
                        "timeout_secs",
                        Json::Int(cfg.baseline_timeout.as_secs() as i64),
                    ),
                ]),
                None => obj(vec![("configured", Json::Bool(false))]),
            },
        ),
        ("scripts", Json::Array(script_json)),
        (
            "summary",
            obj(vec![
                ("total", Json::Int(reports.len() as i64)),
                ("ok", Json::Int(n_ok as i64)),
                ("failed", Json::Int(n_failed as i64)),
                ("parity_failed", Json::Int(n_parity_failed as i64)),
                (
                    "total_ms",
                    if any_timed {
                        Json::Float(total_ms)
                    } else {
                        Json::Null
                    },
                ),
                (
                    "peak_rss_mb",
                    peak_rss.map(Json::Float).unwrap_or(Json::Null),
                ),
            ]),
        ),
        ("timings_emitted", Json::Bool(timings_emitted)),
        (
            "warnings",
            Json::Array(if debug_refused {
                vec![s(
                    "debug build: timing refused (use --release, or --allow-debug to override)",
                )]
            } else if gate_failed {
                vec![s("parity gate failed: timings withheld")]
            } else {
                vec![]
            }),
        ),
    ]);

    // Human table.
    let json_to_stdout = cfg.json_out.as_deref() == Some("-");
    let mut table = String::new();
    let _ = writeln!(
        table,
        "pyne-bench {VERSION} ({build_kind}) backend={} bars={bars_desc} tol={} baseline={}",
        cfg.backend.as_str(),
        cfg.tol,
        if cfg.baseline_cmd.is_some() {
            "on"
        } else {
            "off"
        }
    );
    let show_timing_cols = reports.iter().any(|r| r.median_ms.is_some());
    if show_timing_cols {
        let _ = writeln!(
            table,
            "{:<44} {:<15} {:<9} {:>9} {:>10} {:>9}",
            "script", "status", "parity", "cold ms", "median ms", "us/bar"
        );
        let _ = writeln!(table, "{}", "-".repeat(100));
    } else {
        let _ = writeln!(table, "{:<44} {:<15} {:<9}", "script", "status", "parity");
        let _ = writeln!(table, "{}", "-".repeat(70));
    }
    for r in &reports {
        let name: String = r.name.chars().take(44).collect();
        let parity = match &r.parity {
            ParityOutcome::Pass => "pass",
            ParityOutcome::Skipped(_) => "skipped",
            ParityOutcome::Mismatch { .. } => "MISMATCH",
            ParityOutcome::Error(_) => "error",
        };
        if show_timing_cols {
            let cold = r
                .cold_ms
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "-".into());
            let med = r
                .median_ms
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "-".into());
            let upb = r
                .us_per_bar
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "-".into());
            let _ = writeln!(
                table,
                "{name:<44} {:<15} {:<9} {:>9} {:>10} {:>9}",
                r.status, parity, cold, med, upb
            );
        } else {
            let _ = writeln!(table, "{name:<44} {:<15} {:<9}", r.status, parity);
        }
        if let Some(err) = &r.error {
            let one_line: String = err.chars().take(200).collect();
            let _ = writeln!(table, "    error: {one_line}");
        }
    }
    let _ = writeln!(
        table,
        "summary: {}/{} ok, {} failed; parity gate {}; timings {}",
        n_ok,
        reports.len(),
        n_failed,
        if gate_failed { "FAILED" } else { "pass" },
        if timings_emitted {
            "emitted"
        } else {
            "withheld"
        }
    );
    if any_timed {
        let _ = writeln!(
            table,
            "total: {:.2} ms (sum of per-script medians){}",
            total_ms,
            peak_rss
                .map(|m| format!("; peak rss {m:.1} MB"))
                .unwrap_or_else(|| "; peak rss n/a".to_string())
        );
    }

    if json_to_stdout {
        eprint!("{table}");
        println!("{}", report.to_compact());
    } else {
        print!("{table}");
    }

    if let Some(path) = &cfg.json_out {
        if path != "-" {
            if let Err(e) = std::fs::write(path, report.to_compact()) {
                eprintln!("pyne-bench: cannot write --json {path}: {e}");
                return 2;
            }
        }
    }

    if gate_failed || n_failed > 0 {
        1
    } else if debug_refused {
        eprintln!(
            "pyne-bench: debug build refuses to emit timing numbers; re-run in release mode or pass --allow-debug"
        );
        2
    } else {
        0
    }
}

fn check_parity(
    cmd: &str,
    script: &Path,
    bars_path: &Path,
    values: &[Value],
    cfg: &Config,
    _name: &str,
) -> ParityOutcome {
    let stdout = match run_baseline(cmd, script, bars_path, cfg.baseline_timeout) {
        Ok(s) => s,
        Err(e) => return ParityOutcome::Error(e),
    };
    let theirs = match parse_baseline_output(&stdout) {
        Ok(v) => v,
        Err(e) => return ParityOutcome::Error(e),
    };
    let ours: Vec<Json> = values.iter().map(value_to_json).collect();
    match first_divergence(&ours, &theirs, cfg.tol) {
        Some(d) => ParityOutcome::Mismatch {
            bar: d.bar,
            ours: d.ours,
            theirs: d.theirs,
        },
        None => ParityOutcome::Pass,
    }
}
