//! End-to-end runs of `run` and `gate` against a fake `perf` script, so the whole pipeline
//! (spawning, parsing, interleaving, statistics, exit codes) is tested on any machine.
//! The real `perf` is exercised by `tests/real_perf.rs` and the container suite.

mod common;

use std::path::Path;

use assert_cmd::Command;
use common::{fake_perf_dir, script_text};
use predicates::prelude::*;

const BASE: [(&str, u32); 3] = [
    ("main;parse", 1000),
    ("main;hot_loop", 2000),
    ("main;io", 500),
];
const SLOW: [(&str, u32); 3] = [
    ("main;parse", 1000),
    ("main;hot_loop", 2800),
    ("main;io", 500),
];

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new(head: &[(&str, u32)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("base.txt"), script_text(&BASE)).unwrap();
        std::fs::write(dir.path().join("head.txt"), script_text(head)).unwrap();
        std::fs::write(
            dir.path().join("blamegraph.toml"),
            "[run]\nruns = 6\nwarmup = 0\nsample_hz = 1000\n[stats]\nmax_cv = 1000.0\n",
        )
        .unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn cmd(&self, path_env: &str) -> Command {
        let mut c = Command::cargo_bin("blamegraph").unwrap();
        c.current_dir(self.path())
            .env("PATH", path_env)
            .env_remove("NO_COLOR");
        c
    }

    fn path_with_fake_perf(&self) -> String {
        let bin = fake_perf_dir(self.path());
        format!("{}:/usr/bin:/bin", bin.display())
    }
}

#[test]
fn gate_fails_on_regression_and_names_hot_loop() {
    let e = Env::new(&SLOW);
    e.cmd(&e.path_with_fake_perf())
        .args([
            "gate",
            "--base",
            "cat base.txt",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("hot_loop"));
    for f in [
        "verdict.json",
        "report.md",
        "report.sarif",
        "diff.svg",
        "meta.json",
    ] {
        assert!(e.path().join("out").join(f).is_file(), "{f}");
    }
    assert!(e.path().join("out/base/run-0006/cpu.folded").is_file());
}

#[test]
fn gate_passes_when_nothing_changed() {
    let e = Env::new(&BASE);
    e.cmd(&e.path_with_fake_perf())
        .args([
            "gate",
            "--base",
            "cat base.txt",
            "--head",
            "cat base.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(0);
}

#[test]
fn run_then_compare_then_report_matches_gate() {
    let e = Env::new(&SLOW);
    let p = e.path_with_fake_perf();
    e.cmd(&p)
        .args([
            "run",
            "--base",
            "cat base.txt",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .success();
    e.cmd(&p)
        .args(["compare", "--base", "out", "--head", "out", "--out", "out"])
        .assert()
        .code(1);
    e.cmd(&p).args(["report", "out"]).assert().success();
}

#[test]
fn baseline_gate_compares_head_to_stored_runs() {
    let e = Env::new(&SLOW);
    let p = e.path_with_fake_perf();
    e.cmd(&p)
        .args([
            "run",
            "--base",
            "cat base.txt",
            "--head",
            "cat base.txt",
            "--out",
            "stored",
        ])
        .assert()
        .success();
    e.cmd(&p)
        .args([
            "gate",
            "--baseline",
            "stored",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("hot_loop"));
    assert!(!e.path().join("out/base").exists());
}

#[test]
fn too_few_runs_is_inconclusive() {
    let e = Env::new(&SLOW);
    e.cmd(&e.path_with_fake_perf())
        .args([
            "gate",
            "--runs",
            "3",
            "--base",
            "cat base.txt",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(4);
}

#[test]
fn perf_missing_exits_3() {
    let e = Env::new(&SLOW);
    // An empty PATH and absolute commands: perf may live in /usr/bin on the machine running this.
    e.cmd("/nonexistent")
        .args([
            "run",
            "--base",
            "/bin/cat base.txt",
            "--head",
            "/bin/cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("perf` was not found"));
}

#[test]
fn perf_paranoid_exits_3_with_advice() {
    let e = Env::new(&SLOW);
    e.cmd(&e.path_with_fake_perf())
        .env("FAKE_PERF_MODE", "paranoid")
        .args([
            "run",
            "--base",
            "cat base.txt",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("perf_event_paranoid"));
}

#[test]
fn command_not_found_exits_2() {
    let e = Env::new(&SLOW);
    e.cmd(&e.path_with_fake_perf())
        .args([
            "run",
            "--base",
            "no-such-program-xyz",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("command not found"));
}

#[test]
fn empty_profile_exits_3() {
    let e = Env::new(&SLOW);
    std::fs::write(e.path().join("empty.txt"), "").unwrap();
    e.cmd(&e.path_with_fake_perf())
        .args([
            "run",
            "--base",
            "cat empty.txt",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("no samples"));
}

#[test]
fn missing_base_and_baseline_exits_2() {
    let e = Env::new(&SLOW);
    e.cmd(&e.path_with_fake_perf())
        .args(["run", "--head", "cat head.txt", "--out", "out"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--base"));
}

#[test]
fn unknown_metric_in_flag_exits_2() {
    let e = Env::new(&SLOW);
    e.cmd(&e.path_with_fake_perf())
        .args([
            "run",
            "--metrics",
            "gpu",
            "--base",
            "cat base.txt",
            "--head",
            "cat head.txt",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("gpu"));
}

/// The GitHub Action exports `BLAMEGRAPH_SHIM` as an empty string when it is given its own
/// binary and so has no shim. An empty value must mean "not set", not a usage error.
#[test]
fn empty_shim_and_alloc_profile_environment_variables_are_ignored() {
    let e = Env::new(&SLOW);
    e.cmd(&e.path_with_fake_perf())
        .env("BLAMEGRAPH_SHIM", "")
        .env("BLAMEGRAPH_ALLOC_PROFILE", "")
        .args([
            "gate",
            "--base",
            "cat base.txt",
            "--head",
            "cat head.txt",
            "--out",
            "out",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("hot_loop"));
}
