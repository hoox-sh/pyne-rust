// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Integration tests for the `pyne` binary (`src/bin/pyne.rs`).
//!
//! The golden comparison is against `pyne::eval::eval_bars` in-process: the
//! CLI is expected to print the same per-bar values, one per line, with na
//! rendered as `na`. The CLI is spawned via `CARGO_BIN_EXE_pyne`.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use pyne::eval::{eval_bars, Bar, Value, DEFAULT_RANDOM_SEED};
use pyne::parser::parse;

const BIN: &str = env!("CARGO_BIN_EXE_pyne");

// ---------- helpers ----------

fn run(args: &[&str], stdin: Option<&[u8]>) -> (i32, Vec<u8>, Vec<u8>) {
    run_env(args, stdin, &[])
}

fn run_env(args: &[&str], stdin: Option<&[u8]>, envs: &[(&str, &str)]) -> (i32, Vec<u8>, Vec<u8>) {
    let mut cmd = Command::new(BIN);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    // Scrub PYNE_BACKEND by default so the host environment cannot leak in.
    if !envs.iter().any(|(k, _)| *k == "PYNE_BACKEND") {
        cmd.env_remove("PYNE_BACKEND");
    }
    let mut child = cmd
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pyne");
    if let Some(bytes) = stdin {
        // The child may exit before reading all of stdin (e.g. `pyne eval -
        // --bars -` exits(2) on a bad invocation). The pipe then closes under
        // us and write_all fails with BrokenPipe. That is the expected
        // outcome, not a test failure: the assertions below inspect the
        // child's exit code, stdout and stderr, so swallow BrokenPipe and
        // keep any other I/O error visible.
        match child.stdin.as_mut().expect("stdin piped").write_all(bytes) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(e) => panic!("write stdin: {e}"),
        }
    }
    let out = child.wait_with_output().expect("wait on pyne");
    let code = out.status.code().unwrap_or(-1); // -1: killed by signal
    (code, out.stdout, out.stderr)
}

struct TempTree(PathBuf);

impl TempTree {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pyne-cli-itest-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempTree(dir)
    }

    fn write(&self, name: &str, contents: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, contents).unwrap();
        p
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 100.0, 1_700_000_000),
        Bar::new(11.0, 13.0, 10.0, 12.5, 200.0, 1_700_086_400),
        Bar::new(12.5, 14.0, 11.0, 12.0, 150.0, 1_700_172_800),
        Bar::new(12.0, 12.5, 10.5, 11.5, 300.0, 1_700_259_200),
        Bar::new(11.5, 13.5, 11.0, 13.0, 250.0, 1_700_345_600),
        Bar::new(13.0, 13.5, 12.0, 12.5, 175.0, 1_700_432_000),
        Bar::new(12.5, 14.5, 12.0, 14.0, 400.0, 1_700_518_400),
        Bar::new(14.0, 15.0, 13.5, 14.5, 500.0, 1_700_604_800),
    ]
}

fn bars_csv() -> Vec<u8> {
    let mut s = String::from("open,high,low,close,volume,time\n");
    for b in test_bars() {
        s.push_str(&format!(
            "{},{},{},{},{},{}\n",
            b.open, b.high, b.low, b.close, b.volume, b.time
        ));
    }
    s.into_bytes()
}

/// The CLI's documented text rendering, mirrored for the golden comparison.
fn render_text(v: &Value) -> String {
    match v {
        Value::Na => "na".to_string(),
        Value::Bool(b) => (if *b { "true" } else { "false" }).to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f}"),
        Value::Str(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        other => format!("{other:?}"),
    }
}

fn render_json_value(v: &Value) -> String {
    match v {
        Value::Na => "null".to_string(),
        Value::Bool(b) => (if *b { "true" } else { "false" }).to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => {
            if f.is_finite() {
                format!("{f}")
            } else {
                "null".to_string()
            }
        }
        Value::Str(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        other => format!("\"{other:?}\""),
    }
}

fn eval_in_process(src: &str) -> Vec<Value> {
    let script = parse(src).expect("script must parse");
    eval_bars(&script, &test_bars()).expect("script must eval")
}

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn fuzz_bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| (xorshift64(&mut state) & 0xff) as u8)
        .collect()
}

fn assert_not_a_crash(code: i32, stderr: &[u8]) {
    let text = String::from_utf8_lossy(stderr);
    assert!(
        [0, 1, 2].contains(&code),
        "exit code {code} is outside the documented 0/1/2 contract; stderr: {text}"
    );
    assert!(
        !text.contains("panicked"),
        "stderr mentions a panic: {text}"
    );
}

// ---------- check ----------

#[test]
fn check_ok_script_exits_zero_silently() {
    let tmp = TempTree::new("check-ok");
    let script = tmp.write("ok.pine", b"close\n");
    let (code, stdout, stderr) = run(&["check", script.to_str().unwrap()], None);
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));
    assert!(stdout.is_empty(), "stdout must be empty on success");
}

#[test]
fn check_parse_error_exits_one_with_diagnostic() {
    let tmp = TempTree::new("check-bad");
    let script = tmp.write("bad.pine", b"plot(close\n");
    let (code, _stdout, stderr) = run(&["check", script.to_str().unwrap()], None);
    let stderr = String::from_utf8(stderr).unwrap();
    assert_eq!(code, 1);
    assert!(stderr.contains(": error:"), "stderr: {stderr}");
    assert!(stderr.contains("bad.pine"), "stderr: {stderr}");
    // line:col diagnostics, one per line
    assert!(stderr.matches(':').count() >= 2, "stderr: {stderr}");
}

#[test]
fn check_missing_file_exits_two() {
    let (code, _stdout, stderr) = run(&["check", "definitely-not-here-9f3a2.pine"], None);
    assert_eq!(code, 2);
    assert!(String::from_utf8_lossy(&stderr).contains("cannot read"));
}

#[test]
fn check_stdin_script_ok() {
    let (code, stdout, _stderr) = run(&["check", "-"], Some(b"close\n"));
    assert_eq!(code, 0);
    assert!(stdout.is_empty());
}

#[test]
fn check_missing_library_reports_and_exits_one() {
    let tmp = TempTree::new("check-lib");
    let script = tmp.write("needs_lib.pine", b"import nope/missing/1\n");
    let (code, _stdout, stderr) = run(&["check", script.to_str().unwrap()], None);
    let stderr = String::from_utf8(stderr).unwrap();
    assert_eq!(code, 1, "stderr: {stderr}");
    assert!(stderr.contains("nope/missing/1"), "stderr: {stderr}");
    assert!(stderr.contains("not found"), "stderr: {stderr}");
}

// ---------- eval: golden against in-process eval_bars ----------

#[test]
fn eval_stdout_matches_in_process_eval_bars() {
    let tmp = TempTree::new("golden");
    let bars = tmp.write("bars.csv", &bars_csv());
    let script = tmp.write("golden.pine", b"close\n");

    let (code, stdout, stderr) = run(
        &[
            "eval",
            script.to_str().unwrap(),
            "--bars",
            bars.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));

    let expected: String = eval_in_process("close\n")
        .iter()
        .map(|v| render_text(v) + "\n")
        .collect();
    assert_eq!(String::from_utf8(stdout).unwrap(), expected);
}

#[test]
fn eval_json_matches_in_process_eval_bars() {
    let tmp = TempTree::new("json-golden");
    let bars = tmp.write("bars.csv", &bars_csv());
    let script = tmp.write("golden.pine", b"close\n");

    let (code, stdout, stderr) = run(
        &[
            "eval",
            script.to_str().unwrap(),
            "--bars",
            bars.to_str().unwrap(),
            "--format",
            "json",
        ],
        None,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));
    let stdout = String::from_utf8(stdout).unwrap();
    let line = stdout.trim_end_matches('\n');
    assert!(
        !stdout[..stdout.len() - 1].contains('\n'),
        "JSON must be one line"
    );

    let values: String = eval_in_process("close\n")
        .iter()
        .map(render_json_value)
        .collect::<Vec<_>>()
        .join(",");
    let expected = format!(
        "{{\"version\":1,\"bars\":8,\"timeframe\":\"D\",\"seed\":{DEFAULT_RANDOM_SEED},\"values\":[{values}],\"plots\":[],\"alerts\":[],\"logs\":[]}}"
    );
    assert_eq!(line, expected);
    assert!(!stdout.contains("NaN"));
}

#[test]
fn eval_json_maps_na_to_null() {
    let tmp = TempTree::new("json-na");
    let bars = tmp.write("bars.csv", &bars_csv());
    let script = tmp.write("na.pine", b"na\n");
    let (code, stdout, _stderr) = run(
        &[
            "eval",
            script.to_str().unwrap(),
            "--bars",
            bars.to_str().unwrap(),
            "--format",
            "json",
        ],
        None,
    );
    assert_eq!(code, 0);
    let stdout = String::from_utf8(stdout).unwrap();
    assert!(stdout.contains("\"values\":[null,null,null,null,null,null,null,null]"));
    assert!(!stdout.contains("NaN"));
}

// ---------- eval: determinism ----------

#[test]
fn eval_bars_synth_is_byte_identical_across_runs() {
    let script = b"math.random()\n";
    let run_once = || {
        let tmp = TempTree::new("det");
        let script_path = tmp.write("rand.pine", script);
        let (code, stdout, _stderr) = run(
            &["eval", script_path.to_str().unwrap(), "--bars-synth", "16"],
            None,
        );
        (code, stdout)
    };
    let (code1, out1) = run_once();
    let (code2, out2) = run_once();
    assert_eq!(code1, 0);
    assert_eq!(code2, 0);
    assert_eq!(out1, out2, "same inputs must produce byte-identical stdout");
}

#[test]
fn eval_seed_changes_random_sequence() {
    let tmp = TempTree::new("seed");
    let script = tmp.write("rand.pine", b"math.random()\n");
    let p = script.to_str().unwrap();
    let (_, def, _) = run(&["eval", p, "--bars-synth", "8"], None);
    let (_, seed1, _) = run(&["eval", p, "--bars-synth", "8", "--seed", "1"], None);
    let (_, seed2, _) = run(&["eval", p, "--bars-synth", "8", "--seed", "2"], None);
    assert_ne!(def, seed1, "default seed must differ from --seed 1");
    assert_ne!(
        seed1, seed2,
        "different seeds must produce different streams"
    );
}

#[test]
fn eval_explicit_default_seed_matches_default() {
    let tmp = TempTree::new("seed-default");
    let script = tmp.write("rand.pine", b"math.random()\n");
    let p = script.to_str().unwrap();
    let (_, implicit, _) = run(&["eval", p, "--bars-synth", "4"], None);
    let (_, explicit, _) = run(
        &[
            "eval",
            p,
            "--bars-synth",
            "4",
            "--seed",
            &format!("0x{DEFAULT_RANDOM_SEED:X}"),
        ],
        None,
    );
    assert_eq!(implicit, explicit);
}

// ---------- eval: stdin ----------

#[test]
fn eval_script_from_stdin() {
    let tmp = TempTree::new("stdin-script");
    let bars = tmp.write("bars.csv", &bars_csv());
    let (code, stdout, stderr) = run(
        &["eval", "-", "--bars", bars.to_str().unwrap()],
        Some(b"close\n"),
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));
    assert_eq!(String::from_utf8(stdout).unwrap().lines().count(), 8);
}

#[test]
fn eval_bars_from_stdin_csv_and_json() {
    let tmp = TempTree::new("stdin-bars");
    let script = tmp.write("s.pine", b"close\n");
    let p = script.to_str().unwrap();

    let (code, stdout, stderr) = run(&["eval", p, "--bars", "-"], Some(&bars_csv()));
    assert_eq!(code, 0, "csv stdin: {}", String::from_utf8_lossy(&stderr));
    assert_eq!(String::from_utf8(stdout).unwrap().lines().count(), 8);

    let json = br#"[{"open":10,"high":12,"low":9,"close":11,"volume":100,"time":1700000000}]"#;
    let (code, stdout, stderr) = run(&["eval", p, "--bars", "-"], Some(json));
    assert_eq!(code, 0, "json stdin: {}", String::from_utf8_lossy(&stderr));
    assert_eq!(String::from_utf8(stdout).unwrap().trim(), "11");
}

#[test]
fn eval_both_script_and_bars_from_stdin_exits_2() {
    let (code, _stdout, stderr) = run(&["eval", "-", "--bars", "-"], Some(b"close\n"));
    assert_eq!(code, 2);
    assert!(String::from_utf8_lossy(&stderr).contains("stdin"));
}

// ---------- eval: usage errors and backend policy ----------

#[test]
fn eval_requires_bars() {
    let tmp = TempTree::new("no-bars");
    let script = tmp.write("s.pine", b"close\n");
    let (code, _stdout, _stderr) = run(&["eval", script.to_str().unwrap()], None);
    assert_eq!(code, 2);
}

#[test]
fn eval_rejects_both_bars_sources() {
    let tmp = TempTree::new("both-bars");
    let script = tmp.write("s.pine", b"close\n");
    let (code, _stdout, _stderr) = run(
        &[
            "eval",
            script.to_str().unwrap(),
            "--bars",
            "whatever.csv",
            "--bars-synth",
            "8",
        ],
        None,
    );
    assert_eq!(code, 2);
}

#[test]
fn eval_rejects_unknown_format() {
    let tmp = TempTree::new("fmt");
    let script = tmp.write("s.pine", b"close\n");
    let (code, _stdout, stderr) = run(
        &[
            "eval",
            script.to_str().unwrap(),
            "--bars-synth",
            "4",
            "--format",
            "yaml",
        ],
        None,
    );
    assert_eq!(code, 2);
    assert!(String::from_utf8_lossy(&stderr).contains("--format"));
}

#[test]
fn eval_rejects_zero_and_huge_bars_synth() {
    let tmp = TempTree::new("synth-cap");
    let script = tmp.write("s.pine", b"close\n");
    let p = script.to_str().unwrap();
    let (code, _stdout, _stderr) = run(&["eval", p, "--bars-synth", "0"], None);
    assert_eq!(code, 2);
    let (code, _stdout, _stderr) = run(&["eval", p, "--bars-synth", "1000001"], None);
    assert_eq!(code, 2);
}

#[test]
fn eval_rejects_bad_seed() {
    let tmp = TempTree::new("bad-seed");
    let script = tmp.write("s.pine", b"math.random()\n");
    let p = script.to_str().unwrap();
    for bad in ["abc", "-1", "1.5", "0x"] {
        let (code, _stdout, _stderr) = run(&["eval", p, "--bars-synth", "2", "--seed", bad], None);
        assert_eq!(code, 2, "seed {bad:?} must be rejected");
    }
}

#[test]
fn eval_script_error_exits_one_with_bar_prefix() {
    let tmp = TempTree::new("eval-err");
    let script = tmp.write("boom.pine", b"nope_undefined_function\n");
    let (code, _stdout, stderr) = run(
        &["eval", script.to_str().unwrap(), "--bars-synth", "4"],
        None,
    );
    let stderr = String::from_utf8(stderr).unwrap();
    assert_eq!(code, 1, "stderr: {stderr}");
    assert!(stderr.contains("bar 0:"), "stderr: {stderr}");
}

#[test]
fn pyne_backend_compiled_is_refused() {
    let tmp = TempTree::new("backend");
    let script = tmp.write("s.pine", b"close\n");
    let (code, _stdout, stderr) = run_env(
        &["eval", script.to_str().unwrap(), "--bars-synth", "2"],
        None,
        &[("PYNE_BACKEND", "compiled")],
    );
    let stderr = String::from_utf8(stderr).unwrap();
    assert_eq!(code, 1);
    assert!(stderr.contains("VM-only"), "stderr: {stderr}");
}

#[test]
fn pyne_backend_bogus_is_a_usage_error() {
    let tmp = TempTree::new("backend-bogus");
    let script = tmp.write("s.pine", b"close\n");
    let (code, _stdout, _stderr) = run_env(
        &["eval", script.to_str().unwrap(), "--bars-synth", "2"],
        None,
        &[("PYNE_BACKEND", "bogus")],
    );
    assert_eq!(code, 2);
}

#[test]
fn pyne_backend_vm_and_auto_are_fine() {
    let tmp = TempTree::new("backend-ok");
    let script = tmp.write("s.pine", b"close\n");
    let p = script.to_str().unwrap();
    for value in ["vm", "auto", "VM"] {
        let (code, _stdout, _stderr) = run_env(
            &["eval", p, "--bars-synth", "2"],
            None,
            &[("PYNE_BACKEND", value)],
        );
        assert_eq!(code, 0, "PYNE_BACKEND={value} must be accepted");
    }
}

// ---------- misc CLI surface ----------

#[test]
fn help_and_version_are_zero_and_unknown_command_is_two() {
    let (code, stdout, _) = run(&["--help"], None);
    assert_eq!(code, 0);
    assert!(String::from_utf8(stdout).unwrap().contains("pyne eval"));

    let (code, stdout, _) = run(&["--version"], None);
    assert_eq!(code, 0);
    assert!(String::from_utf8(stdout)
        .unwrap()
        .starts_with(concat!("pyne ", env!("CARGO_PKG_VERSION"))));

    let (code, _stdout, _) = run(&["bogus-command"], None);
    assert_eq!(code, 2);
}

#[test]
fn timeframe_flag_is_accepted_and_echoed() {
    let tmp = TempTree::new("timeframe");
    let script = tmp.write("s.pine", b"close\n");
    let p = script.to_str().unwrap();
    let (code, stdout, _) = run(
        &[
            "eval",
            p,
            "--bars-synth",
            "2",
            "--timeframe",
            "4H",
            "--format",
            "json",
        ],
        None,
    );
    assert_eq!(code, 0);
    assert!(String::from_utf8(stdout)
        .unwrap()
        .contains("\"timeframe\":\"4H\""));
}

// ---------- fuzz-lite: never panic, always a documented exit code ----------

#[test]
fn fuzz_lite_random_bytes_as_script_check() {
    for i in 0..200u64 {
        // Bias every 4th case toward printable ASCII to hit the parser more often.
        let mut bytes = fuzz_bytes(0xC0FFEE + i, (i as usize % 180) + 1);
        if i % 4 == 3 {
            for b in bytes.iter_mut() {
                *b = 32 + (*b % 95);
            }
        }
        let (code, _stdout, stderr) = run(&["check", "-"], Some(&bytes));
        assert_not_a_crash(code, &stderr);
    }
}

#[test]
fn fuzz_lite_random_bytes_as_script_eval() {
    for i in 0..200u64 {
        let mut bytes = fuzz_bytes(0xBADC0DE + i, (i as usize % 180) + 1);
        if i % 4 == 3 {
            for b in bytes.iter_mut() {
                *b = 32 + (*b % 95);
            }
        }
        let tmp = TempTree::new("fuzz-eval-script");
        let script = tmp.write("fuzz.pine", &bytes);
        let (code, _stdout, stderr) = run(
            &["eval", script.to_str().unwrap(), "--bars-synth", "4"],
            None,
        );
        assert_not_a_crash(code, &stderr);
    }
}

#[test]
fn fuzz_lite_random_bytes_as_bars() {
    let tmp = TempTree::new("fuzz-bars");
    let script = tmp.write("s.pine", b"close\n");
    let p = script.to_str().unwrap();
    for i in 0..200u64 {
        let mut bytes = fuzz_bytes(0xF00DCAFE + i, (i as usize % 512) + 1);
        match i % 4 {
            // Bias a quarter of inputs toward JSON-looking, a quarter toward CSV-ish.
            0 => bytes.insert(0, b'['),
            1 => {
                let mut csv = b"open,high,low,close,volume,time\n".to_vec();
                csv.extend_from_slice(&bytes);
                bytes = csv;
            }
            _ => {}
        }
        let (code, _stdout, stderr) = run(&["eval", p, "--bars", "-"], Some(&bytes));
        assert_not_a_crash(code, &stderr);
    }
}

#[test]
fn eval_host_columns_from_json() {
    let tmp = TempTree::new("host-cols-json");
    for (name, expected) in [
        ("aggressor_side", "1\nna\nna\n2\n"),
        ("bid", "10.5\n10.5\nna\n42\n"),
        ("ask", "20.5\n20.5\nna\nna\n"),
    ] {
        let script = tmp.write(
            format!("{name}.pine").as_str(),
            format!("{name}\n").as_bytes(),
        );
        let p = script.to_str().unwrap().to_string();
        let json = br#"[
            {"open":1,"high":2,"low":0.5,"close":1.5,"volume":10,"time":1700000000,"bid":10.5,"ask":20.5,"aggressor_side":1},
            {"open":2,"high":3,"low":1.5,"close":2.5,"volume":11,"time":1700000060,"ask":20.5},
            {"open":3,"high":4,"low":2.5,"close":3.5,"volume":12,"time":1700000120,"bid":null,"ask":null},
            {"open":4,"high":5,"low":3.5,"close":4.5,"volume":13,"time":1700000180,"bid":42.0,"aggressor_side":2}
        ]"#;
        let (code, stdout, stderr) = run(
            &["eval", &p, "--bars", "-", "--timeframe", "1T"],
            Some(json),
        );
        assert_eq!(
            code,
            0,
            "{name}: stderr: {}",
            String::from_utf8_lossy(&stderr)
        );
        assert_eq!(String::from_utf8(stdout).unwrap(), expected, "{name}");
    }
}

#[test]
fn eval_host_columns_from_csv() {
    let tmp = TempTree::new("host-cols-csv");
    let csv = b"open,high,low,close,volume,time,bid,ask,aggressor_side\n\
1,2,0.5,1.5,10,1700000000,10.5,20.5,1\n\
2,3,1.5,2.5,11,1700000060,15.5,,2\n\
3,4,2.5,3.5,12,1700000120,,,,3\n";
    for (src, expected) in [
        ("aggressor_side", "1\n2\nna\n"),
        ("bid", "10.5\n15.5\nna\n"),
        ("ask", "20.5\nna\nna\n"),
    ] {
        let script = tmp.write(
            format!("{src}.pine").as_str(),
            format!("{src}\n").as_bytes(),
        );
        let p = script.to_str().unwrap().to_string();
        let (code, stdout, stderr) =
            run(&["eval", &p, "--bars", "-", "--timeframe", "1T"], Some(csv));
        assert_eq!(
            code,
            0,
            "{src}: stderr: {}",
            String::from_utf8_lossy(&stderr)
        );
        assert_eq!(String::from_utf8(stdout).unwrap(), expected, "{src}");
    }
}
