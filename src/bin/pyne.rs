// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `pyne` — the pyne command-line interface.
//!
//! Two subcommands:
//!
//! * `pyne check <script.pine|->` — parse and statically validate a script
//!   (no execution). Exits 0 on success (silent), 1 on script diagnostics,
//!   2 on usage/IO errors.
//! * `pyne eval <script.pine|-> --bars FILE | --bars-synth N` — run the
//!   script bar-by-bar and print the per-bar value of the last statement.
//!
//! VM-only by design: this binary never selects the JIT backend, even when
//! built with the `jit` feature. stdout is data; stderr is diagnostics.

#[path = "../bars.rs"]
mod bars;

use std::io::{Read, Write};
use std::path::PathBuf;

use pyne::ast::{ConstantValue, Script, Stmt};
use pyne::eval::{self, Backend, EvalOptions, Value, DEFAULT_RANDOM_SEED};
use pyne::lexer::Span;
use pyne::parser::parse;

use bars::{CsvMode, Json};

// Caps mirrored by the CLI (bars.rs holds the shared parser only).
/// Maximum number of bars accepted from a file, stdin, or `--bars-synth`.
const MAX_BARS: usize = 1_000_000;
/// Maximum bytes read from a bars file or stdin (64 MiB).
const MAX_BARS_BYTES: u64 = 64 * 1024 * 1024;

const EXIT_OK: u8 = 0;
const EXIT_SCRIPT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;

fn version_line() -> String {
    let mut features: Vec<&str> = Vec::new();
    if cfg!(feature = "jit") {
        features.push("jit");
    }
    if cfg!(feature = "jit-verify") {
        features.push("jit-verify");
    }
    if cfg!(feature = "parallel") {
        features.push("parallel");
    }
    let features = if features.is_empty() {
        "none".to_string()
    } else {
        features.join(",")
    };
    format!(
        "pyne {} (backend: vm; features: {features})",
        env!("CARGO_PKG_VERSION")
    )
}

const HELP: &str = "\
pyne — run Pine Script v6 sources (pyne-rust)

USAGE:
    pyne check [options] <script.pine|->
    pyne eval  [options] <script.pine|->
    pyne help [check|eval]
    pyne --help
    pyne --version

COMMANDS:
    check   Parse and statically validate a script. No execution.
    eval    Run a script bar-by-bar over a bar series.

EVAL OPTIONS:
    --bars FILE          Bars file: CSV (header row with
                         open,high,low,close,volume,time, any column order,
                         case-insensitive) or JSON (an array of objects with
                         the same keys; time is epoch seconds). '-' reads
                         stdin; stdin format is sniffed ('[' = JSON, else
                         CSV). A file is treated as CSV iff its extension is
                         .csv, and as JSON iff it is .json (case-insensitive);
                         any other extension (or none) is an error. Max 64 MiB
                         / 1,000,000 bars.
    --bars-synth N       Deterministic synthetic bars (1..=1,000,000).
                         Same generator as pyne-bench. For smoke tests, not
                         for performance claims.
    --timeframe TF       Chart timeframe for timeframe.* (default: D).
                         Empty/whitespace means D.
    --seed N             PRNG seed for math.random. Decimal or 0x hex.
                         Default: the engine default (0x5EED5EED5EED5EED).
    --format text|json   Output format (default: text).
    --library-path DIR   Library search path (repeatable). Imports resolve
                         as DIR/<namespace>/<name>/<version>.pine; first
                         match wins. No network, no registry.

CHECK OPTIONS:
    --library-path DIR   As above. Import resolution is checked statically;
                         library *definitions* are not executed (use `pyne
                         eval` for full load fidelity).

ENVIRONMENT:
    PYNE_BACKEND         The pyne CLI always runs the VM. `vm` or `auto`
                         select the VM; `compiled` (or `jit`) is refused
                         with exit 1; any other value is rejected (exit 2).
                         PYNE_BACKEND can never make this binary run JIT code.

EXIT CODES:
    0  ok (check passed; eval completed)
    1  script failure (parse/validation diagnostics, or \"bar N: ...\" eval
       error; also PYNE_BACKEND=compiled)
    2  usage or IO error (bad flags, unreadable/oversized input, bad bars)

OUTPUT:
    check   stdout stays empty; diagnostics go to stderr as
            <file>:<line>:<col>: error: <message>.
    eval    --format text: one line per bar, the value of the script's last
            statement, unboxed; `na` prints as `na`; strings are JSON-quoted;
            non-finite floats print as NaN/inf/-inf.
            --format json: one JSON object on a single line:
            {\"version\":1,\"bars\":N,\"timeframe\":\"D\",\"seed\":123,
             \"values\":[...],\"plots\":[...],\"alerts\":[...],\"logs\":[...]}
            na maps to null; NaN/inf are rejected (the run fails with
            exit 1 before any JSON is printed). The schema is unstable
            until 1.0 and may change in any 0.x release.

    stdout is data; stderr is diagnostics; nothing else is written to stdout.
";

const HELP_CHECK: &str = "\
pyne check [OPTIONS] <script.pine|->

Parse and statically validate a Pine Script v6 source file without executing
it. With `-` as the script, the source is read from stdin.

OPTIONS:
    --library-path DIR   Add a library search path (repeatable). Import
                         statements are validated statically: resolution
                         (missing library / version mismatch / traversal),
                         syntax of the library file, and nested imports.
                         Library *definitions* are not executed.
    -h, --help           Show this help.

EXIT CODES:
    0  the script (and any imported libraries) parse and resolve
    1  a diagnostic was reported (stderr, one '<file>:<line>:<col>: error:
       ...' line each)
    2  usage or IO error (missing/unreadable script, bad flags)
";

const HELP_EVAL: &str = "\
pyne eval [OPTIONS] <script.pine|->

Parse and run a Pine Script v6 file bar-by-bar over a bar series.

OPTIONS:
    --bars FILE          Bars file: CSV (header open,high,low,close,volume,time,
                         any order, case-insensitive) or JSON array of bar
                         objects. '-' reads stdin ('[' => JSON, else CSV).
                         A file must use the .csv (CSV) or .json (JSON)
                         extension; any other extension is an error.
                         Unknown columns are rejected. Max 64 MiB / 1,000,000 bars.
    --bars-synth N       Deterministic synthetic bars, 1..=1,000,000.
    --timeframe TF       Chart timeframe for timeframe.* (default: D;
                         empty/whitespace means D).
    --seed N             PRNG seed for math.random (decimal or 0x hex).
                         Default: engine default (0x5EED5EED5EED5EED).
    --format text|json   Output format (default: text).
    --library-path DIR   Library search path (repeatable).
    -h, --help           Show this help.

Exactly one of --bars / --bars-synth is required.

EXIT CODES:
    0  ran to completion; the per-bar values are on stdout
    1  script failure ('<file>:<line>:<col>: error: ...' on stderr;
       eval errors carry a 'bar N: ' prefix)
    2  usage or IO error (bad flags, missing bars, unreadable/oversized
       bars input, unknown --format, PYNE_BACKEND rejected)
";

fn main() {
    std::process::exit(run())
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {
            eprintln!("pyne: missing command\n\n{HELP}");
            EXIT_USAGE as i32
        }
        Some("-h") | Some("--help") => {
            print!("{HELP}");
            0
        }
        Some("-V") | Some("--version") => {
            println!("{}", version_line());
            0
        }
        Some("help") => match args.get(1).map(String::as_str) {
            None => {
                print!("{HELP}");
                0
            }
            Some("check") => {
                print!("{HELP_CHECK}");
                0
            }
            Some("eval") => {
                print!("{HELP_EVAL}");
                0
            }
            Some(other) => {
                eprintln!("pyne: unknown help topic `{other}` (expected `check` or `eval`)");
                EXIT_USAGE as i32
            }
        },
        Some("check") => cmd_check(&args[1..]) as i32,
        Some("eval") => cmd_eval(&args[1..]) as i32,
        Some(other) => {
            eprintln!("pyne: unknown command `{other}`\ntry 'pyne --help'");
            EXIT_USAGE as i32
        }
    }
}

// ────────────────────────────── argument helpers ──────────────────────────────

/// Take the value for a flag: inline (`--flag=value`) wins over the next arg.
fn take_value(
    args: &[String],
    idx: &mut usize,
    inline: Option<String>,
    what: &str,
) -> Result<String, String> {
    match inline {
        Some(v) => Ok(v),
        None => {
            *idx += 1;
            match args.get(*idx) {
                Some(v) => Ok(v.clone()),
                None => Err(format!("missing value for {what}")),
            }
        }
    }
}

/// Split `--flag=value` into (flag, Some(value)); everything else passes through.
fn split_flag(arg: &str) -> (&str, Option<String>) {
    match arg.split_once('=') {
        Some((k, v)) if k.starts_with("--") => (k, Some(v.to_string())),
        _ => (arg, None),
    }
}

/// The effective chart timeframe: trimmed; empty/whitespace means `D`.
fn effective_timeframe(tf: Option<&str>) -> String {
    match tf.map(str::trim) {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => "D".to_string(),
    }
}

fn parse_seed(s: &str) -> Result<u64, String> {
    let t = s.trim();
    let parsed = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => t.parse::<u64>(),
    };
    parsed.map_err(|_| {
        format!("--seed must be an unsigned 64-bit integer (decimal or 0x hex), got `{s}`")
    })
}

// ────────────────────────────── shared reading ──────────────────────────────

struct Source {
    /// File name used in diagnostics (`<stdin>` for piped input).
    label: String,
    text: String,
}

fn read_script(path: &str) -> Result<Source, String> {
    if path == "-" {
        let mut buf = Vec::new();
        std::io::stdin()
            .lock()
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read script from stdin: {e}"))?;
        let text = String::from_utf8(buf)
            .map_err(|e| format!("<stdin>: input is not valid UTF-8 ({e})"))?;
        Ok(Source {
            label: "<stdin>".to_string(),
            text,
        })
    } else {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read script {path}: {e}"))?;
        let text = String::from_utf8(bytes).map_err(|_| format!("{path}: not valid UTF-8"))?;
        Ok(Source {
            label: path.to_string(),
            text,
        })
    }
}

/// Read stdin (when `path == "-"`) or the file at `path`, enforcing the
/// 64 MiB cap.
fn read_bars_bytes(path: &str) -> Result<(String, Vec<u8>), String> {
    if path == "-" {
        let mut buf = Vec::new();
        std::io::stdin()
            .lock()
            .take(MAX_BARS_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read bars from stdin: {e}"))?;
        if buf.len() as u64 > MAX_BARS_BYTES {
            return Err(format!(
                "bars from stdin exceed the {} MiB limit",
                MAX_BARS_BYTES / (1024 * 1024)
            ));
        }
        Ok(("<stdin>".to_string(), buf))
    } else {
        let label = path.to_string();
        let meta =
            std::fs::metadata(path).map_err(|e| format!("cannot read bars file {path}: {e}"))?;
        if meta.len() > MAX_BARS_BYTES {
            return Err(format!(
                "bars file {path} is {} bytes (limit is {} MiB)",
                meta.len(),
                MAX_BARS_BYTES / (1024 * 1024)
            ));
        }
        let file =
            std::fs::File::open(path).map_err(|e| format!("cannot read bars file {path}: {e}"))?;
        let mut buf = Vec::with_capacity(meta.len() as usize);
        file.take(MAX_BARS_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read bars file {path}: {e}"))?;
        if buf.len() as u64 > MAX_BARS_BYTES {
            return Err(format!(
                "bars file {path} exceeds the {} MiB limit",
                MAX_BARS_BYTES / (1024 * 1024)
            ));
        }
        Ok((label, buf))
    }
}

fn bars_from_bytes(
    label: &str,
    bytes: &[u8],
    is_stdin: bool,
) -> Result<Vec<pyne::eval::Bar>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| format!("{label}: bars input is not valid UTF-8"))?;
    let is_csv = if is_stdin {
        // Sniffer: first non-whitespace byte `[` means JSON, anything else CSV.
        !matches!(text.bytes().find(|b| !b.is_ascii_whitespace()), Some(b'['))
    } else {
        match std::path::Path::new(label)
            .extension()
            .and_then(|e| e.to_str())
        {
            Some(ext) if ext.eq_ignore_ascii_case("csv") => true,
            Some(ext) if ext.eq_ignore_ascii_case("json") => false,
            Some(ext) => {
                return Err(format!(
                    "{label}: unsupported bars extension `.{ext}` (use .csv or .json)"
                ));
            }
            None => {
                return Err(format!(
                    "{label}: cannot tell bars format from the file name (expected a .csv or .json extension)"
                ));
            }
        }
    };
    let bars = if is_csv {
        bars::parse_bars_csv(text, CsvMode::Strict)?
    } else {
        bars::parse_bars_json(text, CsvMode::Strict)?
    };
    if bars.is_empty() {
        return Err(format!("{label}: no bars"));
    }
    if bars.len() > MAX_BARS {
        return Err(format!(
            "{label}: {} bars (limit is {MAX_BARS})",
            bars.len()
        ));
    }
    Ok(bars)
}

/// `pyne eval` bars loading shared by both exit paths.
fn load_eval_bars(
    bars_file: Option<&str>,
    bars_synth: Option<usize>,
) -> Result<Vec<pyne::eval::Bar>, String> {
    match (bars_file, bars_synth) {
        (Some(_), Some(_)) => Err("pass only one of --bars and --bars-synth".to_string()),
        (None, None) => Err("no bars given: pass --bars FILE or --bars-synth N".to_string()),
        (Some(path), None) => {
            let is_stdin = path == "-";
            let (label, bytes) = read_bars_bytes(path)?;
            bars_from_bytes(&label, &bytes, is_stdin)
        }
        (None, Some(n)) => Ok(bars::synth_bars(n)),
    }
}

fn diag(file: &str, span: Option<Span>, message: &str) {
    match span {
        Some(sp) => eprintln!("{file}:{}:{}: error: {message}", sp.line, sp.column),
        None => eprintln!("{file}: error: {message}"),
    }
}

// ────────────────────────────── check ──────────────────────────────

fn cmd_check(args: &[String]) -> u8 {
    let mut library_paths: Vec<PathBuf> = Vec::new();
    let mut positionals: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut positional_only = false;
    while i < args.len() {
        let arg = args[i].as_str();
        if !positional_only {
            match arg {
                "--" => {
                    positional_only = true;
                    i += 1;
                    continue;
                }
                "-h" | "--help" => {
                    print!("{HELP_CHECK}");
                    return EXIT_OK;
                }
                _ => {}
            }
            let (key, inline) = split_flag(arg);
            match key {
                "--library-path" => match take_value(args, &mut i, inline, "--library-path") {
                    Ok(v) => library_paths.push(PathBuf::from(v)),
                    Err(e) => {
                        eprintln!("pyne check: {e}");
                        return EXIT_USAGE;
                    }
                },
                _ => {
                    if arg.starts_with('-') && arg != "-" {
                        eprintln!("pyne check: unknown option `{key}`");
                        eprintln!(
                            "usage: pyne check [options] <script.pine|-> (see 'pyne check --help')"
                        );
                        return EXIT_USAGE;
                    }
                    positionals.push(arg.to_string());
                }
            }
            i += 1;
            continue;
        }
        positionals.push(arg.to_string());
        i += 1;
    }
    let script_arg = match positionals.len() {
        1 => positionals.into_iter().next().unwrap(),
        0 => {
            eprintln!("pyne check: missing script argument (or `-` for stdin)");
            return EXIT_USAGE;
        }
        _ => {
            eprintln!(
                "pyne check: expected exactly one script argument, got {}",
                positionals.len()
            );
            return EXIT_USAGE;
        }
    };
    let src = match read_script(&script_arg) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("pyne check: {e}");
            return EXIT_USAGE;
        }
    };
    let script = match parse(&src.text) {
        Ok(s) => s,
        Err(e) => {
            diag(&src.label, Some(e.span), &e.message);
            return EXIT_SCRIPT_FAILURE;
        }
    };
    let issues = check_imports(&src.label, &script, &library_paths);
    if issues.is_empty() {
        EXIT_OK
    } else {
        for issue in &issues {
            eprintln!(
                "{}:{}:{}: error: {}",
                issue.file, issue.line, issue.column, issue.message
            );
        }
        EXIT_SCRIPT_FAILURE
    }
}

// ────────────────────────────── eval ──────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Json,
}

fn cmd_eval(args: &[String]) -> u8 {
    let mut library_paths: Vec<PathBuf> = Vec::new();
    let mut bars_file: Option<String> = None;
    let mut bars_synth: Option<usize> = None;
    let mut timeframe: Option<String> = None;
    let mut seed: Option<u64> = None;
    let mut format = Format::Text;
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0usize;
    let mut positional_only = false;
    while i < args.len() {
        let arg = args[i].as_str();
        if !positional_only {
            match arg {
                "--" => {
                    positional_only = true;
                    i += 1;
                    continue;
                }
                "-h" | "--help" => {
                    print!("{HELP_EVAL}");
                    return EXIT_OK;
                }
                _ => {}
            }
            let (key, inline) = split_flag(arg);
            let mut take = |what: &str| take_value(args, &mut i, inline.clone(), what);
            match key {
                "--bars" => match take("--bars") {
                    Ok(v) => bars_file = Some(v),
                    Err(e) => return usage_err("pyne eval", &e),
                },
                "--bars-synth" => match take("--bars-synth") {
                    Ok(v) => match v.trim().parse::<usize>() {
                        Ok(n) if (1..=MAX_BARS).contains(&n) => bars_synth = Some(n),
                        Ok(_) | Err(_) => {
                            eprintln!(
                                "pyne eval: --bars-synth must be an integer between 1 and {MAX_BARS}, got `{v}`"
                            );
                            return EXIT_USAGE;
                        }
                    },
                    Err(e) => return usage_err("pyne eval", &e),
                },
                "--timeframe" => match take("--timeframe") {
                    Ok(v) => timeframe = Some(v),
                    Err(e) => return usage_err("pyne eval", &e),
                },
                "--seed" => match take("--seed") {
                    Ok(v) => match parse_seed(&v) {
                        Ok(n) => seed = Some(n),
                        Err(e) => {
                            eprintln!("pyne eval: {e}");
                            return EXIT_USAGE;
                        }
                    },
                    Err(e) => return usage_err("pyne eval", &e),
                },
                "--format" => match take("--format") {
                    Ok(v) => match v.as_str() {
                        "text" => format = Format::Text,
                        "json" => format = Format::Json,
                        other => {
                            eprintln!(
                                "pyne eval: unknown --format `{other}` (expected `text` or `json`)"
                            );
                            return EXIT_USAGE;
                        }
                    },
                    Err(e) => return usage_err("pyne eval", &e),
                },
                "--library-path" => match take("--library-path") {
                    Ok(v) => library_paths.push(PathBuf::from(v)),
                    Err(e) => return usage_err("pyne eval", &e),
                },
                _ => {
                    if arg.starts_with('-') && arg != "-" {
                        eprintln!("pyne eval: unknown option `{key}`");
                        eprintln!(
                            "usage: pyne eval [options] <script.pine|-> (see 'pyne eval --help')"
                        );
                        return EXIT_USAGE;
                    }
                    positionals.push(arg.to_string());
                }
            }
            i += 1;
            continue;
        }
        positionals.push(arg.to_string());
        i += 1;
    }

    let script_arg = match positionals.len() {
        1 => positionals.into_iter().next().unwrap(),
        0 => {
            eprintln!("pyne eval: missing script argument (or `-` for stdin)");
            return EXIT_USAGE;
        }
        n => {
            eprintln!("pyne eval: expected exactly one script argument, got {n}");
            return EXIT_USAGE;
        }
    };

    // Ambiguous stdin: both the script and the bars would come from stdin.
    if script_arg == "-" && bars_file.as_deref() == Some("-") {
        eprintln!("pyne eval: both the script and --bars are `-`; only one may read stdin");
        return EXIT_USAGE;
    }

    // Backend policy: the CLI always runs the VM. PYNE_BACKEND is honored
    // only to fail loudly — never to select a different engine.
    if let Ok(v) = std::env::var("PYNE_BACKEND") {
        match Backend::from_env_value(&v) {
            Ok(Backend::Vm) | Ok(Backend::Auto) => {}
            Ok(Backend::Compiled) => {
                eprintln!(
                    "pyne: PYNE_BACKEND={v} requested, but the pyne CLI is VM-only \
                     (it never runs the JIT backend); refusing to run"
                );
                return EXIT_SCRIPT_FAILURE;
            }
            Err(msg) => {
                eprintln!("pyne: {msg}");
                return EXIT_USAGE;
            }
        }
    }

    let bars = match load_eval_bars(bars_file.as_deref(), bars_synth) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("pyne eval: {e}");
            return EXIT_USAGE;
        }
    };

    let src = match read_script(&script_arg) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("pyne eval: {e}");
            return EXIT_USAGE;
        }
    };

    let timeframe = effective_timeframe(timeframe.as_deref());
    let seed = seed.unwrap_or(DEFAULT_RANDOM_SEED);

    let script = match parse(&src.text) {
        Ok(s) => s,
        Err(e) => {
            diag(&src.label, Some(e.span), &e.message);
            return EXIT_SCRIPT_FAILURE;
        }
    };

    let mut options = EvalOptions::with_library_paths(library_paths);
    options.random_seed = seed;
    options.backend = Backend::Vm; // belt and braces: never the JIT.

    let out =
        match eval::eval_bars_full_with_timeframe_and_options(&script, &bars, &timeframe, &options)
        {
            Ok(o) => o,
            Err(e) => {
                diag(&src.label, e.span, &e.message);
                return EXIT_SCRIPT_FAILURE;
            }
        };

    match format {
        Format::Text => write_text_output(&out),
        Format::Json => write_json_output(&out, bars.len(), &timeframe, seed),
    }
}

fn usage_err(cmd: &str, msg: &str) -> u8 {
    eprintln!("{cmd}: {msg}");
    EXIT_USAGE
}

// ────────────────────────────── output ──────────────────────────────

fn text_value(v: &Value) -> String {
    match v {
        Value::Na => "na".to_string(),
        Value::Bool(b) => (if *b { "true" } else { "false" }).to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f}"),
        Value::Str(s) => Json::Str(s.to_string()).to_compact(),
        other => bars::value_to_json(other).to_compact(),
    }
}

fn write_text_output(out: &eval::EvalOutput) -> u8 {
    let stdout = std::io::stdout();
    let mut w = std::io::BufWriter::new(stdout.lock());
    for v in &out.values {
        if let Err(e) = writeln!(w, "{}", text_value(v)) {
            eprintln!("pyne: failed to write to stdout: {e}");
            return EXIT_USAGE;
        }
    }
    if let Err(e) = w.flush() {
        eprintln!("pyne: failed to write to stdout: {e}");
        return EXIT_USAGE;
    }
    EXIT_OK
}

fn json_value(v: &Value) -> Result<Json, String> {
    bars::value_to_json_checked(v)
}

/// The plot argument as of the bar the call ran on.
///
/// `PlotRecord::values` stores the call's payload verbatim, and a series
/// argument stays a series handle. `value_to_json` renders a series at its
/// *current* (final) bar, so using it for every record would repeat the last
/// value on every bar. Index the series back to the record's bar instead.
/// `Series` buffers are padded to the current bar, so `len - 1 - bar` is the
/// right offset at the end of the run.
fn plot_value_at(v: &Value, bar: usize, bars_len: usize) -> Result<Json, String> {
    match v {
        Value::Series(sr) => {
            let back = bars_len.saturating_sub(1).saturating_sub(bar);
            json_value(&sr.value_at(back))
        }
        other => json_value(other),
    }
}

fn build_json(
    out: &eval::EvalOutput,
    bars_len: usize,
    timeframe: &str,
    seed: u64,
) -> Result<Json, String> {
    let values: Vec<Json> = out
        .values
        .iter()
        .enumerate()
        .map(|(i, v)| json_value(v).map_err(|e| format!("values[{i}]: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let plots: Vec<Json> = out
        .plots
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let value = p
                .values
                .first()
                .map(|v| {
                    plot_value_at(v, p.bar, bars_len).map_err(|e| format!("plots[{i}].value: {e}"))
                })
                .transpose()?
                .unwrap_or(Json::Null);
            Ok(Json::Object(vec![
                ("bar".to_string(), Json::Int(p.bar as i64)),
                ("kind".to_string(), Json::Str(p.kind.to_string())),
                (
                    "title".to_string(),
                    p.title.clone().map(Json::Str).unwrap_or(Json::Null),
                ),
                ("value".to_string(), value),
            ]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let alerts: Vec<Json> = out
        .alert_events
        .iter()
        .map(|a| {
            Json::Object(vec![
                ("bar".to_string(), Json::Int(a.bar as i64)),
                ("message".to_string(), Json::Str(a.message.clone())),
                ("freq".to_string(), Json::Str(a.freq.clone())),
            ])
        })
        .collect();
    let logs: Vec<Json> = out
        .logs
        .iter()
        .map(|l| {
            Json::Object(vec![
                ("bar".to_string(), Json::Int(l.bar as i64)),
                ("level".to_string(), Json::Str(l.level.as_str().to_string())),
                ("message".to_string(), Json::Str(l.message.clone())),
            ])
        })
        .collect();
    Ok(Json::Object(vec![
        ("version".to_string(), Json::Int(1)),
        ("bars".to_string(), Json::Int(bars_len as i64)),
        ("timeframe".to_string(), Json::Str(timeframe.to_string())),
        ("seed".to_string(), Json::UInt(seed)),
        ("values".to_string(), Json::Array(values)),
        ("plots".to_string(), Json::Array(plots)),
        ("alerts".to_string(), Json::Array(alerts)),
        ("logs".to_string(), Json::Array(logs)),
    ]))
}

fn write_json_output(out: &eval::EvalOutput, bars_len: usize, timeframe: &str, seed: u64) -> u8 {
    let line = match build_json(out, bars_len, timeframe, seed) {
        Ok(line) => line,
        Err(e) => {
            // The script produced a value with no JSON representation
            // (non-finite float). Exit 1: a script failure, not a usage error.
            eprintln!("pyne eval: {e}");
            return EXIT_SCRIPT_FAILURE;
        }
    };
    let mut stdout = std::io::stdout().lock();
    if let Err(e) = writeln!(stdout, "{}", line.to_compact()) {
        eprintln!("pyne: failed to write to stdout: {e}");
        return EXIT_USAGE;
    }
    EXIT_OK
}

// ─────────────── static import check for `pyne check` ───────────────
//
// The engine resolves `import` at eval time (libraries are evaluated at
// load). `pyne check` does not execute anything, so it re-implements the
// *resolution* half of the loader statically: same search paths, same
// candidate layout, same error classes (missing library, version mismatch,
// unreadable/malformed library, import cycles), plus a syntax check of the
// imported library itself. What it cannot see without execution: errors
// raised while *evaluating a library's definitions* (e.g. `var x = 1/0` in a
// library body) and duplicate-alias bindings. Those surface at `pyne eval`.
// The candidate-search logic below MIRRORS src/library.rs (`load_inner`);
// the helpers are intentionally small so drift is easy to spot in review.

#[derive(Debug)]
struct ImportIssue {
    file: String,
    line: u32,
    column: u32,
    message: String,
}

fn version_from_constant(c: &ConstantValue) -> Result<i64, String> {
    match c {
        ConstantValue::Int(i) => Ok(*i),
        ConstantValue::Float(f) => {
            if f.fract() == 0.0 && f.abs() <= 9_223_372_036_854_775_808.0 {
                Ok(*f as i64)
            } else {
                Err(format!("library version must be a whole number, got {f}"))
            }
        }
        ConstantValue::Bool(b) => Ok(i64::from(*b)),
        ConstantValue::Str(_) => Err("library version must be a number".to_string()),
    }
}

fn valid_component(part: &str, what: &str) -> Result<(), String> {
    if part.is_empty()
        || part == "."
        || part == ".."
        || part.contains("..")
        || part.contains(['/', '\\'])
        || part.chars().any(char::is_control)
    {
        return Err(format!(
            "invalid library {what} `{part}` (path traversal is not allowed)"
        ));
    }
    Ok(())
}

fn version_from_filename(file: &str) -> Option<i64> {
    file.strip_suffix(".pine")?.parse::<i64>().ok()
}

struct CandidateSearch {
    found: Option<PathBuf>,
    available: Vec<i64>,
    searched: Vec<PathBuf>,
}

fn search_candidates(
    paths: &[PathBuf],
    namespace: &str,
    name: &str,
    version: i64,
) -> CandidateSearch {
    let mut available: Vec<i64> = Vec::new();
    let mut searched = Vec::with_capacity(paths.len());
    let mut found = None;
    for root in paths {
        let dir = root.join(namespace).join(name);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                if let Some(v) = entry.file_name().to_str().and_then(version_from_filename) {
                    if !available.contains(&v) {
                        available.push(v);
                    }
                }
            }
        }
        let candidate = dir.join(format!("{version}.pine"));
        searched.push(candidate.clone());
        if found.is_none() && candidate.is_file() {
            found = Some(candidate);
        }
    }
    available.sort_unstable();
    CandidateSearch {
        found,
        available,
        searched,
    }
}

fn check_import_stmt(
    import: &pyne::ast::Import,
    file: &str,
    paths: &[PathBuf],
    chain: &mut Vec<String>,
    done: &mut std::collections::HashSet<String>,
    depth: usize,
    out: &mut Vec<ImportIssue>,
) {
    let issue = |message: String| ImportIssue {
        file: file.to_string(),
        line: import.span.line,
        column: import.span.column,
        message,
    };

    let version = match version_from_constant(&import.version) {
        Ok(v) => v,
        Err(m) => {
            out.push(issue(m));
            return;
        }
    };
    if let Err(m) = valid_component(&import.namespace, "namespace") {
        out.push(issue(m));
        return;
    }
    if let Err(m) = valid_component(&import.name, "name") {
        out.push(issue(m));
        return;
    }
    let key = format!("{}/{}/{}", import.namespace, import.name, version);
    if chain.iter().any(|k| k == &key) {
        let mut cycle = chain.clone();
        cycle.push(key);
        out.push(issue(format!(
            "import cycle detected: {}",
            cycle.join(" -> ")
        )));
        return;
    }
    if done.contains(&key) {
        return;
    }
    if depth >= 64 {
        out.push(issue("import nesting too deep (limit 64)".to_string()));
        return;
    }
    let search = search_candidates(paths, &import.namespace, &import.name, version);
    let Some(path) = search.found else {
        if paths.is_empty() {
            out.push(issue(format!(
                "library '{key}' not found: no library search paths configured (pass --library-path)"
            )));
        } else if !search.available.is_empty() {
            let have = search
                .available
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            out.push(issue(format!(
                "library '{key}' has no version {version} (available: {have})"
            )));
        } else {
            let searched = search
                .searched
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            out.push(issue(format!(
                "library '{key}' not found (searched: {searched})"
            )));
        }
        return;
    };
    let lib_path = path.display().to_string();
    match std::fs::read_to_string(&path) {
        Err(e) => out.push(issue(format!(
            "library '{key}' at {lib_path}: cannot read file: {e}"
        ))),
        Ok(text) => match parse(&text) {
            Err(e) => out.push(ImportIssue {
                file: lib_path,
                line: e.span.line,
                column: e.span.column,
                message: format!("malformed library '{key}': {}", e.message),
            }),
            Ok(lib) => {
                chain.push(key.clone());
                walk_block(&lib.body, &lib_path, paths, chain, done, out, depth + 1);
                chain.pop();
                done.insert(key);
            }
        },
    }
}

fn walk_stmt(
    stmt: &Stmt,
    file: &str,
    paths: &[PathBuf],
    chain: &mut Vec<String>,
    done: &mut std::collections::HashSet<String>,
    out: &mut Vec<ImportIssue>,
    depth: usize,
) {
    match stmt {
        Stmt::Import(i) => check_import_stmt(i, file, paths, chain, done, depth, out),
        Stmt::Expr(e) => walk_expr(&e.value, file, paths, chain, done, out, depth),
        Stmt::Assign(a) => {
            walk_expr(&a.target, file, paths, chain, done, out, depth);
            if let Some(v) = &a.value {
                walk_expr(v, file, paths, chain, done, out, depth);
            }
            if let Some(t) = &a.r#type {
                walk_expr(t, file, paths, chain, done, out, depth);
            }
        }
        Stmt::ReAssign(a) => {
            walk_expr(&a.target, file, paths, chain, done, out, depth);
            walk_expr(&a.value, file, paths, chain, done, out, depth);
        }
        Stmt::AugAssign(a) => {
            walk_expr(&a.target, file, paths, chain, done, out, depth);
            walk_expr(&a.value, file, paths, chain, done, out, depth);
        }
        Stmt::Break(_) | Stmt::Continue(_) => {}
        Stmt::FunctionDef(f) => {
            for p in &f.args {
                if let Some(d) = &p.default {
                    walk_expr(d, file, paths, chain, done, out, depth);
                }
                if let Some(t) = &p.r#type {
                    walk_expr(t, file, paths, chain, done, out, depth);
                }
            }
            walk_block(&f.body, file, paths, chain, done, out, depth + 1);
            if let Some(r) = &f.returns {
                walk_expr(r, file, paths, chain, done, out, depth);
            }
        }
        Stmt::TypeDef(t) => walk_block(&t.body, file, paths, chain, done, out, depth + 1),
        Stmt::EnumDef(e) => walk_block(&e.body, file, paths, chain, done, out, depth + 1),
    }
}

fn walk_expr(
    expr: &pyne::ast::Expr,
    file: &str,
    paths: &[PathBuf],
    chain: &mut Vec<String>,
    done: &mut std::collections::HashSet<String>,
    out: &mut Vec<ImportIssue>,
    depth: usize,
) {
    use pyne::ast::Expr;
    match expr {
        Expr::Name(_) | Expr::Constant(_) | Expr::Param(_) => {}
        Expr::Attribute(a) => walk_expr(&a.value, file, paths, chain, done, out, depth),
        Expr::Subscript(s) => {
            walk_expr(&s.value, file, paths, chain, done, out, depth);
            if let Some(slice) = &s.slice {
                walk_expr(slice, file, paths, chain, done, out, depth);
            }
        }
        Expr::Call(c) => {
            walk_expr(&c.func, file, paths, chain, done, out, depth);
            for arg in &c.args {
                walk_expr(&arg.value, file, paths, chain, done, out, depth);
            }
        }
        Expr::Tuple(t) => {
            for e in &t.elts {
                walk_expr(e, file, paths, chain, done, out, depth);
            }
        }
        Expr::BinOp(b) => {
            walk_expr(&b.left, file, paths, chain, done, out, depth);
            walk_expr(&b.right, file, paths, chain, done, out, depth);
        }
        Expr::BoolOp(b) => {
            for e in &b.values {
                walk_expr(e, file, paths, chain, done, out, depth);
            }
        }
        Expr::UnaryOp(u) => walk_expr(&u.operand, file, paths, chain, done, out, depth),
        Expr::Compare(c) => {
            walk_expr(&c.left, file, paths, chain, done, out, depth);
            for e in &c.comparators {
                walk_expr(e, file, paths, chain, done, out, depth);
            }
        }
        Expr::Conditional(c) => {
            walk_expr(&c.test, file, paths, chain, done, out, depth);
            walk_expr(&c.body, file, paths, chain, done, out, depth);
            walk_expr(&c.orelse, file, paths, chain, done, out, depth);
        }
        Expr::If(e) => {
            walk_expr(&e.test, file, paths, chain, done, out, depth);
            walk_block(&e.body, file, paths, chain, done, out, depth + 1);
            walk_block(&e.orelse, file, paths, chain, done, out, depth + 1);
        }
        Expr::ForTo(e) => {
            walk_expr(&e.target, file, paths, chain, done, out, depth);
            walk_expr(&e.start, file, paths, chain, done, out, depth);
            walk_expr(&e.end, file, paths, chain, done, out, depth);
            walk_block(&e.body, file, paths, chain, done, out, depth + 1);
            if let Some(step) = &e.step {
                walk_expr(step, file, paths, chain, done, out, depth);
            }
        }
        Expr::ForIn(e) => {
            walk_expr(&e.target, file, paths, chain, done, out, depth);
            walk_expr(&e.iter, file, paths, chain, done, out, depth);
            walk_block(&e.body, file, paths, chain, done, out, depth + 1);
        }
        Expr::While(e) => {
            walk_expr(&e.test, file, paths, chain, done, out, depth);
            walk_block(&e.body, file, paths, chain, done, out, depth + 1);
        }
        Expr::Switch(e) => {
            if let Some(subject) = &e.subject {
                walk_expr(subject, file, paths, chain, done, out, depth);
            }
            for case in &e.cases {
                if let Some(pattern) = &case.pattern {
                    walk_expr(pattern, file, paths, chain, done, out, depth);
                }
                walk_block(&case.body, file, paths, chain, done, out, depth + 1);
            }
        }
        Expr::Once(e) => {
            if let Some(test) = &e.test {
                walk_expr(test, file, paths, chain, done, out, depth);
            }
            walk_block(&e.body, file, paths, chain, done, out, depth + 1);
        }
        Expr::Qualify(q) => walk_expr(&q.value, file, paths, chain, done, out, depth),
        Expr::Specialize(s) => {
            walk_expr(&s.value, file, paths, chain, done, out, depth);
            if let Some(args) = &s.args {
                walk_expr(args, file, paths, chain, done, out, depth);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_block(
    stmts: &[Stmt],
    file: &str,
    paths: &[PathBuf],
    chain: &mut Vec<String>,
    done: &mut std::collections::HashSet<String>,
    out: &mut Vec<ImportIssue>,
    depth: usize,
) {
    if depth > 64 {
        return;
    }
    for stmt in stmts {
        walk_stmt(stmt, file, paths, chain, done, out, depth);
    }
}

fn check_imports(root_file: &str, script: &Script, library_paths: &[PathBuf]) -> Vec<ImportIssue> {
    let mut out = Vec::new();
    let mut chain = Vec::new();
    let mut done = std::collections::HashSet::new();
    walk_block(
        &script.body,
        root_file,
        library_paths,
        &mut chain,
        &mut done,
        &mut out,
        0,
    );
    out
}

// ────────────────────────────── tests ──────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use pyne::eval::{Bar, EvalOptions};

    // ── small temp-dir helper ───────────────────────────────────────

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "pyne-cli-unit-{}-{tag}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }

        fn write(&self, rel: &str, contents: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, contents).unwrap();
            p
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // ── version line / flags ────────────────────────────────────────

    #[test]
    fn version_line_is_vm_only() {
        let line = version_line();
        assert!(line.starts_with("pyne "));
        assert!(line.contains("(backend: vm; features: "));
        assert!(!line.contains("backend: compiled"));
    }

    #[test]
    fn parse_seed_decimal_and_hex() {
        assert_eq!(parse_seed("0").unwrap(), 0);
        assert_eq!(parse_seed("42").unwrap(), 42);
        assert_eq!(
            parse_seed("0x5EED5EED5EED5EED").unwrap(),
            0x5EED_5EED_5EED_5EED
        );
        assert_eq!(parse_seed("0X10").unwrap(), 16);
        assert_eq!(parse_seed(&u64::MAX.to_string()).unwrap(), u64::MAX);
        assert_eq!(parse_seed(" 42 ").unwrap(), 42);
    }

    #[test]
    fn parse_seed_rejects_garbage() {
        for bad in ["", "0x", "abc", "-1", "1.5", "18446744073709551616", "0xZZ"] {
            assert!(parse_seed(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn split_flag_splits_on_first_equals() {
        assert_eq!(split_flag("--seed=1"), ("--seed", Some("1".to_string())));
        assert_eq!(split_flag("--seed"), ("--seed", None));
        assert_eq!(
            split_flag("--bars=a=b"),
            ("--bars", Some("a=b".to_string()))
        );
        assert_eq!(split_flag("-x"), ("-x", None));
        assert_eq!(split_flag("foo=bar"), ("foo=bar", None));
        assert_eq!(split_flag("-"), ("-", None));
    }

    #[test]
    fn take_value_prefers_inline() {
        let args: Vec<String> = vec!["--seed".into(), "9".into()];
        let mut i = 0usize;
        let v = take_value(&args, &mut i, Some("7".into()), "--seed").unwrap();
        assert_eq!(v, "7");
        assert_eq!(i, 0, "inline value must not consume the next arg");
    }

    #[test]
    fn take_value_reads_next_arg_or_errors() {
        let args: Vec<String> = vec!["--seed".into(), "9".into()];
        let mut i = 0usize;
        let v = take_value(&args, &mut i, None, "--seed").unwrap();
        assert_eq!(v, "9");
        assert_eq!(i, 1);

        let mut j = 1usize; // running off the end
        let err = take_value(&args, &mut j, None, "--seed").unwrap_err();
        assert!(err.contains("--seed"));
    }

    #[test]
    fn effective_timeframe_defaults_to_d() {
        assert_eq!(effective_timeframe(None), "D");
        assert_eq!(effective_timeframe(Some("")), "D");
        assert_eq!(effective_timeframe(Some("   ")), "D");
        assert_eq!(effective_timeframe(Some(" 4H ")), "4H");
        assert_eq!(effective_timeframe(Some("15")), "15");
    }

    // ── text renderer ───────────────────────────────────────────────

    #[test]
    fn text_value_renders_scalars() {
        assert_eq!(text_value(&Value::Na), "na");
        assert_eq!(text_value(&Value::Bool(true)), "true");
        assert_eq!(text_value(&Value::Bool(false)), "false");
        assert_eq!(text_value(&Value::Int(-42)), "-42");
        assert_eq!(text_value(&Value::Float(1.5)), "1.5");
        assert_eq!(text_value(&Value::Float(3.0)), "3");
        assert_eq!(text_value(&Value::Str("a\"b".into())), "\"a\\\"b\"");
    }

    // ── JSON output (through the real engine) ───────────────────────

    #[test]
    fn build_json_shape_and_seed() {
        let bars = vec![
            Bar::new(10.0, 12.0, 9.0, 11.0, 100.0, 1_000),
            Bar::new(11.0, 13.0, 10.0, 12.0, 200.0, 2_000),
        ];
        let script = parse("close\n").unwrap();
        let out = eval::eval_bars_full_with_timeframe_and_options(
            &script,
            &bars,
            "D",
            &EvalOptions::default(),
        )
        .expect("eval failed");
        let json = build_json(&out, bars.len(), "D", 42)
            .expect("json must build")
            .to_compact();
        assert!(json.starts_with("{\"version\":1,\"bars\":2,\"timeframe\":\"D\",\"seed\":42,"));
        assert!(json.contains("\"values\":[11,12]"));
        assert!(!json.contains("NaN"));
        // Plots/alerts/logs render as empty arrays for this script.
        assert!(json.contains("\"plots\":[]"));
        assert!(json.contains("\"alerts\":[]"));
        assert!(json.contains("\"logs\":[]"));
    }

    #[test]
    fn build_json_ma_na_for_na_values() {
        let bars = vec![Bar::new(1.0, 1.0, 1.0, 1.0, 1.0, 1_000)];
        let script = parse("na\n").unwrap();
        let out = eval::eval_bars_full_with_timeframe_and_options(
            &script,
            &bars,
            "1H",
            &EvalOptions::default(),
        )
        .expect("eval failed");
        let json = build_json(&out, bars.len(), "1H", 7)
            .expect("json must build")
            .to_compact();
        assert!(json.contains("\"values\":[null]"));
        assert!(json.contains("\"timeframe\":\"1H\""));
    }

    #[test]
    fn build_json_plot_value_is_per_bar() {
        let bars: Vec<Bar> = (1..=5)
            .map(|i| {
                let close = i as f64;
                Bar::new(close, close + 1.0, close - 1.0, close, 100.0, i * 1_000)
            })
            .collect();
        // A raw series must be read at the record's bar, not at the run's end.
        let script = parse("plot(close, title=\"c\")\n").unwrap();
        let out = eval::eval_bars_full_with_timeframe_and_options(
            &script,
            &bars,
            "D",
            &EvalOptions::default(),
        )
        .expect("eval failed");
        let json = build_json(&out, bars.len(), "D", 7)
            .expect("json must build")
            .to_compact();
        assert!(
            json.contains(
                "\"plots\":[{\"bar\":0,\"kind\":\"plot\",\"title\":\"c\",\"value\":1},\
                 {\"bar\":1,\"kind\":\"plot\",\"title\":\"c\",\"value\":2},\
                 {\"bar\":2,\"kind\":\"plot\",\"title\":\"c\",\"value\":3},\
                 {\"bar\":3,\"kind\":\"plot\",\"title\":\"c\",\"value\":4},\
                 {\"bar\":4,\"kind\":\"plot\",\"title\":\"c\",\"value\":5}]"
            ),
            "{json}"
        );

        // ta.sma(close, 3) is na on bars 0-1 and 2, 3, 4 afterwards.
        let script = parse("plot(ta.sma(close, 3), title=\"s\")\n").unwrap();
        let out = eval::eval_bars_full_with_timeframe_and_options(
            &script,
            &bars,
            "D",
            &EvalOptions::default(),
        )
        .expect("eval failed");
        let json = build_json(&out, bars.len(), "D", 7)
            .expect("json must build")
            .to_compact();
        assert!(
            json.contains(
                "\"plots\":[{\"bar\":0,\"kind\":\"plot\",\"title\":\"s\",\"value\":null},\
                 {\"bar\":1,\"kind\":\"plot\",\"title\":\"s\",\"value\":null},\
                 {\"bar\":2,\"kind\":\"plot\",\"title\":\"s\",\"value\":2},\
                 {\"bar\":3,\"kind\":\"plot\",\"title\":\"s\",\"value\":3},\
                 {\"bar\":4,\"kind\":\"plot\",\"title\":\"s\",\"value\":4}]"
            ),
            "{json}"
        );
    }

    #[test]
    fn value_to_json_checked_rejects_non_finite() {
        assert!(bars::value_to_json_checked(&Value::Float(f64::NAN)).is_err());
        assert!(bars::value_to_json_checked(&Value::Float(f64::INFINITY)).is_err());
        assert!(bars::value_to_json_checked(&Value::Float(f64::NEG_INFINITY)).is_err());
        assert!(bars::value_to_json_checked(&Value::Float(1.5)).is_ok());
        // na stays null — it is not a non-finite float.
        assert_eq!(
            bars::value_to_json_checked(&Value::Na)
                .unwrap()
                .to_compact(),
            "null"
        );
        // Non-finite nested inside an array is rejected too, with a path.
        let nested = Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![
            Value::Int(1),
            Value::Float(f64::INFINITY),
        ])));
        assert!(bars::value_to_json_checked(&nested).is_err());
    }

    // ── bars CSV/JSON parsing (shared parser, strict mode) ──────────

    const CSV_HEADER: &str = "open,high,low,close,volume,time";

    #[test]
    fn csv_parses_and_is_column_order_and_case_insensitive() {
        let bars = bars::parse_bars_csv(
            "CLOSE,Volume,TIME,Low,High,Open\n11,100,1000,9,12,10\n",
            bars::CsvMode::Strict,
        )
        .unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].open, 10.0);
        assert_eq!(bars[0].high, 12.0);
        assert_eq!(bars[0].low, 9.0);
        assert_eq!(bars[0].close, 11.0);
        assert_eq!(bars[0].volume, 100.0);
        assert_eq!(bars[0].time, 1000);
    }

    #[test]
    fn csv_crlf_blank_lines_and_trailing_newline() {
        let input = format!("{CSV_HEADER}\r\n1,2,0.5,1.5,10,1000\r\n\r\n3,4,2.5,3.5,20,1001\r\n");
        let bars = bars::parse_bars_csv(&input, bars::CsvMode::Strict).unwrap();
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[1].time, 1001);
    }

    #[test]
    fn csv_strict_rejects_unknown_and_duplicate_columns() {
        let unknown = format!("{CSV_HEADER},extra\n1,2,0.5,1.5,10,1000,x\n");
        let err = bars::parse_bars_csv(&unknown, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("unknown column"), "{err}");
        // Lenient keeps the historical bench behaviour: unknown columns ignored.
        let ok = bars::parse_bars_csv(&unknown, bars::CsvMode::Lenient).unwrap();
        assert_eq!(ok.len(), 1);

        let dup = "open,open,high,low,close,volume,time\n1,2,2,0.5,1.5,10,1000\n";
        let err = bars::parse_bars_csv(dup, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("duplicate column"), "{err}");
    }

    #[test]
    fn csv_missing_column_and_bad_number_and_empty() {
        let missing = "open,high,low,close,volume\n1,2,0.5,1.5,10\n";
        let err = bars::parse_bars_csv(missing, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("missing column `time`"), "{err}");

        let bad = format!("{CSV_HEADER}\n1,2,0.5,lots,10,1000\n");
        let err = bars::parse_bars_csv(&bad, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("bad number"), "{err}");

        let err = bars::parse_bars_csv("", bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("empty"), "{err}");
    }

    #[test]
    fn csv_strict_rejects_non_finite_and_out_of_range_time() {
        let inf = format!("{CSV_HEADER}\ninf,2,0.5,1.5,10,1000\n");
        let err = bars::parse_bars_csv(&inf, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("not a finite number"), "{err}");
        // Lenient tolerates it (historical pyne-bench behaviour).
        assert!(bars::parse_bars_csv(&inf, bars::CsvMode::Lenient).is_ok());

        let huge_time = format!("{CSV_HEADER}\n1,2,0.5,1.5,10,1e30\n");
        let err = bars::parse_bars_csv(&huge_time, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("out of range"), "{err}");
    }

    #[test]
    fn json_bars_parse_and_reject() {
        let good = r#"[{"open":1,"high":2,"low":0.5,"close":1.5,"volume":10,"time":1000}]"#;
        let bars = bars::parse_bars_json(good, bars::CsvMode::Strict).unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].time, 1000);

        // Float time is accepted (truncated toward zero).
        let float_time = r#"[{"open":1,"high":2,"low":0.5,"close":1.5,"volume":10,"time":1000.0}]"#;
        assert_eq!(
            bars::parse_bars_json(float_time, bars::CsvMode::Strict).unwrap()[0].time,
            1000
        );

        let missing = r#"[{"open":1,"high":2,"low":0.5,"close":1.5}]"#;
        let err = bars::parse_bars_json(missing, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("`volume`"), "{err}");

        let not_array = r#"{"open":1}"#;
        let err = bars::parse_bars_json(not_array, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("array"), "{err}");

        // 1e999 parses as f64 infinity and must be rejected in Strict mode.
        let overflow = r#"[{"open":1e999,"high":2,"low":0.5,"close":1.5,"volume":10,"time":1000}]"#;
        let err = bars::parse_bars_json(overflow, bars::CsvMode::Strict).unwrap_err();
        assert!(err.contains("not a finite number"), "{err}");
    }

    #[test]
    fn bars_from_bytes_sniffs_stdin_and_uses_extension_for_files() {
        let json = br#"[{"open":1,"high":2,"low":0.5,"close":1.5,"volume":10,"time":1000}]"#;
        // stdin: leading `[` means JSON.
        let bars = bars_from_bytes("<stdin>", json, true).unwrap();
        assert_eq!(bars.len(), 1);
        // stdin: otherwise CSV.
        let csv = format!("{CSV_HEADER}\n1,2,0.5,1.5,10,1000\n");
        let bars = bars_from_bytes("<stdin>", csv.as_bytes(), true).unwrap();
        assert_eq!(bars.len(), 1);
        // Files: extension decides, not content. Anything but .csv/.json is an error.
        assert!(bars_from_bytes("/tmp/x.json", json, false).is_ok());
        assert!(bars_from_bytes("/tmp/x.JSON", json, false).is_ok());
        assert!(bars_from_bytes("/tmp/x.csv", json, false).is_err());
        let err = bars_from_bytes("/tmp/x.txt", json, false).unwrap_err();
        assert!(err.contains("unsupported bars extension"), "{err}");
        let err = bars_from_bytes("/tmp/x", json, false).unwrap_err();
        assert!(err.contains("extension"), "{err}");
        // Empty input is an error, never a panic or an empty Ok.
        let err = bars_from_bytes("<stdin>", b"   ", true).unwrap_err();
        assert!(err.contains("bars"), "{err}");
        // Whitespace before `[` still sniffs as JSON.
        let mut padded = b"  \n".to_vec();
        padded.extend_from_slice(json);
        assert_eq!(bars_from_bytes("<stdin>", &padded, true).unwrap().len(), 1);
    }

    #[test]
    fn load_eval_bars_validates_flag_combinations() {
        let err = load_eval_bars(None, None).unwrap_err();
        assert!(err.contains("no bars"), "{err}");
        let err = load_eval_bars(Some("a.csv"), Some(5)).unwrap_err();
        assert!(err.contains("only one of"), "{err}");
        let bars = load_eval_bars(None, Some(4)).unwrap();
        assert_eq!(bars.len(), 4);
    }

    #[test]
    fn synth_bars_is_deterministic() {
        let a = bars::synth_bars(8);
        let b = bars::synth_bars(8);
        assert_eq!(a.len(), 8);
        assert_eq!(a[0].time, 1_700_000_000);
        assert_eq!(a[7].time, 1_700_000_000 + 7 * 86_400);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.open.to_bits(), y.open.to_bits());
            assert_eq!(x.high.to_bits(), y.high.to_bits());
            assert_eq!(x.close.to_bits(), y.close.to_bits());
            assert_eq!(x.volume.to_bits(), y.volume.to_bits());
        }
    }

    // ── static import check ─────────────────────────────────────────

    fn import_script(body: &str) -> Script {
        parse(body).expect("script must parse")
    }

    fn check_in(dir: &TempDir, script: &str) -> Vec<ImportIssue> {
        let script = import_script(script);
        check_imports("test.pine", &script, &[dir.path().to_path_buf()])
    }

    #[test]
    fn import_check_resolves_nested_library() {
        let tmp = TempDir::new("resolve");
        tmp.write("foo/bar/1.pine", "x = 1\n");
        let issues = check_in(&tmp, "import foo/bar/1\n");
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn import_check_reports_missing_version_with_available_list() {
        let tmp = TempDir::new("version");
        tmp.write("foo/bar/1.pine", "x = 1\n");
        let issues = check_in(&tmp, "import foo/bar/2\n");
        assert_eq!(issues.len(), 1);
        assert!(
            issues[0].message.contains("has no version 2"),
            "{}",
            issues[0].message
        );
        assert!(
            issues[0].message.contains("available: 1"),
            "{}",
            issues[0].message
        );
    }

    #[test]
    fn import_check_reports_missing_library_and_missing_paths() {
        let tmp = TempDir::new("missing");
        let issues = check_in(&tmp, "import foo/bar/1\n");
        assert_eq!(issues.len(), 1);
        assert!(
            issues[0].message.contains("not found"),
            "{}",
            issues[0].message
        );

        // No library search paths at all.
        let script = import_script("import foo/bar/1\n");
        let issues = check_imports("test.pine", &script, &[]);
        assert_eq!(issues.len(), 1);
        assert!(
            issues[0].message.contains("no library search paths"),
            "{}",
            issues[0].message
        );
    }

    #[test]
    fn import_check_reports_malformed_library() {
        let tmp = TempDir::new("malformed");
        tmp.write("foo/bar/1.pine", "this is (not pine\n");
        let issues = check_in(&tmp, "import foo/bar/1\n");
        assert_eq!(issues.len(), 1);
        assert!(
            issues[0].message.contains("malformed library"),
            "{}",
            issues[0].message
        );
    }

    #[test]
    fn import_check_reports_cycle() {
        let tmp = TempDir::new("cycle");
        tmp.write("cycle/one/1.pine", "import cycle/two/1\n");
        tmp.write("cycle/two/1.pine", "import cycle/one/1\n");
        let issues = check_in(&tmp, "import cycle/one/1\n");
        assert!(
            issues.iter().any(|i| i.message.contains("import cycle")),
            "{issues:?}"
        );
    }

    #[test]
    fn import_check_reports_nested_missing_library() {
        let tmp = TempDir::new("nested");
        tmp.write("foo/bar/1.pine", "import baz/qux/1\n");
        let issues = check_in(&tmp, "import foo/bar/1\n");
        assert_eq!(issues.len(), 1);
        assert!(
            issues[0].message.contains("baz/qux/1"),
            "{}",
            issues[0].message
        );
        assert!(issues[0].file.ends_with("1.pine"), "{}", issues[0].file);
    }

    #[test]
    fn import_check_valid_components() {
        assert!(valid_component("my-lib", "name").is_ok());
        assert!(valid_component("foo", "namespace").is_ok());
        assert!(valid_component("", "name").is_err());
        assert!(valid_component("..", "name").is_err());
        assert!(valid_component("a..b", "name").is_err());
        assert!(valid_component("a/b", "name").is_err());
        assert!(valid_component("a\\b", "name").is_err());
        assert!(valid_component("a\u{7}b", "name").is_err());
    }

    #[test]
    fn version_from_constant_rules() {
        assert_eq!(version_from_constant(&ConstantValue::Int(3)).unwrap(), 3);
        assert_eq!(
            version_from_constant(&ConstantValue::Float(2.0)).unwrap(),
            2
        );
        assert!(version_from_constant(&ConstantValue::Float(2.5)).is_err());
        assert_eq!(
            version_from_constant(&ConstantValue::Bool(true)).unwrap(),
            1
        );
        assert_eq!(
            version_from_constant(&ConstantValue::Bool(false)).unwrap(),
            0
        );
        assert!(version_from_constant(&ConstantValue::Str("1".to_string())).is_err());
    }
}
