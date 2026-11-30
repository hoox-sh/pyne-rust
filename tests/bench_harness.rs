// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! End-to-end tests for `pyne-bench` (src/bin/pyne-bench.rs).
//!
//! Uses the real binary (`env!("CARGO_BIN_EXE_pyne-bench")`) against tiny
//! synthetic corpora in a temp dir. Bars stay small so the suite is fast.
//! Timing is only exercised under `--allow-debug` (debug builds must refuse
//! to emit timings otherwise).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_pyne-bench");

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pyne-bench-it-{}-{tag}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_corpus(dir: &Path, scripts: &[(&str, &str)]) -> PathBuf {
    let corpus = dir.join("corpus");
    fs::create_dir_all(&corpus).expect("create corpus dir");
    for (name, src) in scripts {
        fs::write(corpus.join(name), src).expect("write script");
    }
    corpus
}

fn run(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .output()
        .expect("spawn pyne-bench")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn echo_baseline_reports_parity_and_timings() {
    let tmp = TempDir::new("echo");
    let corpus = write_corpus(
        &tmp.0,
        &[
            ("close_mul2.pine", "close * 2\n"),
            ("sma.pine", "ta.sma(close, 3)\n"),
        ],
    );
    let report = tmp.0.join("report.json");
    let baseline = format!("\"{BIN}\" emit");
    let out = run(&[
        "--corpus",
        corpus.to_str().unwrap(),
        "--bars-synth",
        "16",
        "--backend",
        "interpreter",
        "--repeat",
        "2",
        "--warmup",
        "1",
        "--allow-debug",
        "--baseline-cmd",
        &baseline,
        "--json",
        report.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "expected exit 0, got {:?}\nstdout: {}\nstderr: {}",
        out.status.code(),
        stdout(&out),
        stderr(&out)
    );
    let table = stdout(&out);
    assert!(
        table.contains("us/bar"),
        "timings missing from table:\n{table}"
    );
    let json = fs::read_to_string(&report).expect("read report.json");
    assert!(
        json.contains("\"status\":\"pass\""),
        "expected parity pass entries:\n{json}"
    );
    assert!(
        json.contains("\"timings_emitted\":true"),
        "expected timings_emitted=true:\n{json}"
    );
    assert!(
        json.contains("\"median_ms\""),
        "expected median_ms in report:\n{json}"
    );
}

#[test]
fn wrong_baseline_exits_nonzero_and_withholds_timings() {
    let tmp = TempDir::new("wrong");
    let corpus = write_corpus(&tmp.0, &[("close_mul2.pine", "close * 2\n")]);
    let report = tmp.0.join("report.json");
    let wrong = concat!(
        "sh ",
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bench/wrong_baseline.sh"
    );
    let out = run(&[
        "--corpus",
        corpus.to_str().unwrap(),
        "--bars-synth",
        "8",
        "--repeat",
        "2",
        "--warmup",
        "1",
        "--allow-debug",
        "--baseline-cmd",
        wrong,
        "--json",
        report.to_str().unwrap(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "wrong baseline must exit 1\nstdout: {}\nstderr: {}",
        stdout(&out),
        stderr(&out)
    );
    let combined = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        combined.contains("first divergent bar 0"),
        "expected the first divergent bar to be reported:\n{combined}"
    );
    assert!(
        !stdout(&out).contains("us/bar"),
        "timings must not be printed when parity fails:\n{}",
        stdout(&out)
    );
    let json = fs::read_to_string(&report).expect("read report.json");
    assert!(
        json.contains("\"timings_emitted\":false"),
        "expected timings_emitted=false:\n{json}"
    );
    assert!(
        json.contains("\"first_divergent_bar\":0"),
        "expected first_divergent_bar=0:\n{json}"
    );
    assert!(
        !json.contains("\"median_ms\""),
        "no timing numbers may be emitted:\n{json}"
    );
}

#[test]
fn invalid_script_is_reported_not_fatal() {
    let tmp = TempDir::new("mixed");
    let corpus = write_corpus(
        &tmp.0,
        &[
            ("good_a.pine", "close * 2\n"),
            ("good_b.pine", "math.max(open, close)\n"),
            ("broken.pine", "close +\n"),
        ],
    );
    let report = tmp.0.join("report.json");
    let out = run(&[
        "--corpus",
        corpus.to_str().unwrap(),
        "--bars-synth",
        "8",
        "--repeat",
        "1",
        "--warmup",
        "0",
        "--allow-debug",
        "--json",
        report.to_str().unwrap(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "one bad script must fail the run (exit 1) without aborting it\nstdout: {}\nstderr: {}",
        stdout(&out),
        stderr(&out)
    );
    let table = stdout(&out);
    for name in ["good_a.pine", "good_b.pine", "broken.pine"] {
        assert!(table.contains(name), "missing {name} in table:\n{table}");
    }
    assert!(
        table.contains("parse_error"),
        "broken script must be reported as parse_error:\n{table}"
    );
    let json = fs::read_to_string(&report).expect("read report.json");
    assert!(
        json.contains("\"ok\":2") && json.contains("\"failed\":1"),
        "expected 2 ok / 1 failed in summary:\n{json}"
    );
    assert!(
        json.contains("\"status\":\"parse_error\""),
        "expected a parse_error entry:\n{json}"
    );
    // The two good scripts must still have been timed.
    assert_eq!(
        json.matches("\"median_ms\"").count(),
        2,
        "expected timings for the two good scripts:\n{json}"
    );
}

#[test]
fn baseline_larger_than_pipe_buffer_completes() {
    // Regression: a baseline emitting one value per bar at 10k bars writes
    // ~370 KB, far beyond the OS pipe buffer. run_baseline must drain the
    // child's stdout/stderr while it runs instead of waiting for exit first,
    // or the child blocks on write and the run dies as a spurious timeout.
    let tmp = TempDir::new("ten-k-bars");
    let corpus = write_corpus(&tmp.0, &[("close_mul2.pine", "close * 2\n")]);
    let report = tmp.0.join("report.json");
    let baseline = format!("\"{BIN}\" emit");
    let out = run(&[
        "--corpus",
        corpus.to_str().unwrap(),
        "--bars-synth",
        "10000",
        "--repeat",
        "1",
        "--warmup",
        "0",
        "--allow-debug",
        "--baseline-cmd",
        &baseline,
        "--json",
        report.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "10k-bar baseline run must exit 0, got {:?}\nstdout: {}\nstderr: {}",
        out.status.code(),
        stdout(&out),
        stderr(&out)
    );
    let json = fs::read_to_string(&report).expect("read report.json");
    assert!(
        json.contains("\"count\":10000"),
        "expected 10000 bars in report:\n{}",
        &json[..json.len().min(400)]
    );
    assert!(
        json.contains("\"status\":\"pass\""),
        "expected parity pass:\n{json}"
    );
    assert!(
        json.contains("\"timings_emitted\":true"),
        "expected timings to be emitted:\n{json}"
    );
}

#[test]
fn debug_build_refuses_timing_without_allow_flag() {
    let tmp = TempDir::new("debug-refusal");
    let corpus = write_corpus(&tmp.0, &[("close_mul2.pine", "close * 2\n")]);
    let report = tmp.0.join("report.json");
    let out = run(&[
        "--corpus",
        corpus.to_str().unwrap(),
        "--bars-synth",
        "8",
        "--json",
        report.to_str().unwrap(),
    ]);
    let json = fs::read_to_string(&report).expect("read report.json");
    if cfg!(debug_assertions) {
        assert_eq!(
            out.status.code(),
            Some(2),
            "debug build must refuse to emit timings\nstdout: {}\nstderr: {}",
            stdout(&out),
            stderr(&out)
        );
        assert!(
            json.contains("\"timings_emitted\":false"),
            "expected timings_emitted=false:\n{json}"
        );
        assert!(
            !json.contains("\"median_ms\""),
            "no timing numbers may be emitted:\n{json}"
        );
    } else {
        assert_eq!(out.status.code(), Some(0));
        assert!(json.contains("\"timings_emitted\":true"));
    }
}

#[test]
fn library_path_flag_resolves_imports_and_is_repeatable() {
    let tmp = TempDir::new("library-path");
    // Two roots providing the same `smoke/testlib/1` coordinate with different
    // bodies, plus one empty root, to prove repeatability and first-match-wins.
    for (root, value) in [("root-a", "111.0"), ("root-b", "222.0")] {
        let lib_dir = tmp.0.join(root).join("smoke").join("testlib");
        fs::create_dir_all(&lib_dir).expect("create library dir");
        fs::write(
            lib_dir.join("1.pine"),
            format!("// SPDX-License-Identifier: MPL-2.0\nlibrary(title='TestLib')\nexport answer() => {value}\n"),
        )
        .expect("write library");
    }
    let empty = tmp.0.join("empty");
    fs::create_dir_all(&empty).expect("create empty dir");

    let corpus = write_corpus(
        &tmp.0,
        &[(
            "uses_lib.pine",
            "import smoke/testlib/1 as tl\ntl.answer()\n",
        )],
    );
    let corpus_s = corpus.to_str().unwrap().to_string();
    let script_s = corpus.join("uses_lib.pine").to_str().unwrap().to_string();
    let empty_s = empty.to_str().unwrap().to_string();
    let root_a = tmp.0.join("root-a").to_str().unwrap().to_string();
    let root_b = tmp.0.join("root-b").to_str().unwrap().to_string();

    // No --library-path: imports do not resolve; the script fails, exit 1.
    let out = run(&[
        "--corpus",
        &corpus_s,
        "--bars-synth",
        "4",
        "--repeat",
        "1",
        "--warmup",
        "0",
        "--allow-debug",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "without --library-path the import must fail\nstdout: {}\nstderr: {}",
        stdout(&out),
        stderr(&out)
    );
    let combined = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        combined.contains("no library search paths configured"),
        "expected the missing-search-path error:\n{combined}"
    );

    // Repeatable flag; an empty first root is skipped in favor of the second.
    let report = tmp.0.join("report.json");
    let report_s = report.to_str().unwrap().to_string();
    let out = run(&[
        "--corpus",
        &corpus_s,
        "--bars-synth",
        "4",
        "--repeat",
        "1",
        "--warmup",
        "0",
        "--allow-debug",
        "--library-path",
        &empty_s,
        "--library-path",
        &root_b,
        "--json",
        &report_s,
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "repeated --library-path must resolve the import\nstdout: {}\nstderr: {}",
        stdout(&out),
        stderr(&out)
    );
    let json = fs::read_to_string(&report).expect("read report.json");
    assert!(
        json.contains("\"status\":\"ok\""),
        "expected the importing script to be ok:\n{json}"
    );

    // First match wins, and both engines honor the flag (checked via `emit`).
    for backend in ["interpreter", "ir"] {
        let out = run(&[
            "emit",
            "--script",
            &script_s,
            "--bars-synth",
            "2",
            "--backend",
            backend,
            "--library-path",
            &root_a,
            "--library-path",
            &root_b,
        ]);
        assert!(
            out.status.success(),
            "emit ({backend}) failed\nstdout: {}\nstderr: {}",
            stdout(&out),
            stderr(&out)
        );
        assert!(
            stdout(&out).contains("111,111"),
            "first --library-path must win for {backend}: {}",
            stdout(&out)
        );
        let out = run(&[
            "emit",
            "--script",
            &script_s,
            "--bars-synth",
            "2",
            "--backend",
            backend,
            "--library-path",
            &root_b,
        ]);
        assert!(
            out.status.success(),
            "emit ({backend}) failed\nstdout: {}\nstderr: {}",
            stdout(&out),
            stderr(&out)
        );
        assert!(
            stdout(&out).contains("222,222"),
            "second root must serve the import for {backend}: {}",
            stdout(&out)
        );
    }
}
