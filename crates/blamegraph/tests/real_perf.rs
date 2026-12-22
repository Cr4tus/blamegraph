//! End-to-end tests with the real `perf`, the allocation shim and the testbed programs.
//!
//! They only run on Linux with `perf` available and `BLAMEGRAPH_E2E=1`, normally inside the
//! container from `Containerfile` (`just e2e`). Otherwise each test prints a skip notice and
//! passes, so a plain `cargo test` works everywhere.
//!
//! Build first: `cargo build --release -p testbed -p blamegraph-shim`.

use std::path::{Path, PathBuf};

use assert_cmd::Command;

fn enabled() -> bool {
    if std::env::var_os("BLAMEGRAPH_E2E").is_none() {
        eprintln!("SKIPPED: set BLAMEGRAPH_E2E=1 on Linux with perf to run the end-to-end tests");
        return false;
    }
    true
}

/// The release build directory. `CARGO_TARGET_DIR` is honoured so a container can keep its
/// build output apart from a host `target` directory that holds binaries for another OS.
fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
            PathBuf::from,
        )
        .join("release")
}

fn testbed() -> PathBuf {
    std::env::var_os("BLAMEGRAPH_TESTBED")
        .map_or_else(|| target_dir().join("testbed"), PathBuf::from)
}

struct Gate {
    dir: tempfile::TempDir,
}

impl Gate {
    fn new(metrics: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("blamegraph.toml"),
            format!(
                "[run]\nruns = 8\nwarmup = 1\nmetrics = {metrics}\ncall_graph = \"dwarf\"\n\
                 [filter]\nexclude = [\"[unknown]\"]\n"
            ),
        )
        .unwrap();
        Self { dir }
    }

    fn cmd(&self, sub: &str, scenario: &str, extra: &[&str]) -> std::process::Output {
        let tb = testbed();
        let tb = tb.display();
        let mut c = Command::cargo_bin("blamegraph").unwrap();
        c.current_dir(self.dir.path())
            .env(
                "BLAMEGRAPH_SHIM",
                target_dir().join("libblamegraph_shim.so"),
            )
            .args([
                sub,
                "--base",
                &format!("{tb} {scenario} base"),
                "--head",
                &format!("{tb} {scenario} head"),
            ])
            .args(["--out", "out"])
            .args(extra);
        c.output().unwrap()
    }

    fn verdict(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(self.dir.path().join("out/verdict.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }
}

fn describe(o: &std::process::Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn cpu_regression_names_hot_loop() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\"]");
    let o = g.cmd("gate", "cpu", &[]);
    assert_eq!(o.status.code(), Some(1), "{}", describe(&o));
    let v = g.verdict();
    let top = v["culprits"][0]["name"].as_str().unwrap();
    assert!(top.contains("hot_loop"), "culprit was {top}");
    for f in ["report.md", "report.sarif", "diff.svg"] {
        assert!(g.dir.path().join("out").join(f).is_file(), "{f}");
    }
}

#[test]
fn control_passes() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\"]");
    let o = g.cmd("gate", "control", &[]);
    assert_eq!(o.status.code(), Some(0), "{}", describe(&o));
}

#[test]
fn noisy_control_is_never_a_regression() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\"]");
    let o = g.cmd("gate", "noisy", &[]);
    assert!(matches!(o.status.code(), Some(0 | 4)), "{}", describe(&o));
}

#[test]
fn alloc_regression_names_build_index() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\", \"alloc\"]");
    let o = g.cmd("gate", "alloc", &[]);
    assert_eq!(o.status.code(), Some(1), "{}", describe(&o));
    let v = g.verdict();
    let found =
        v["culprits"].as_array().unwrap().iter().any(|c| {
            c["kind"] == "alloc_count" && c["name"].as_str().unwrap().contains("build_index")
        });
    assert!(found, "{}", describe(&o));
}

#[test]
fn lock_regression_names_contended_update() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\", \"lock\"]");
    let o = g.cmd("gate", "lock", &[]);
    if String::from_utf8_lossy(&o.stderr).contains("lock contention skipped") {
        eprintln!("SKIPPED: futex tracepoint not available here");
        return;
    }
    assert_eq!(o.status.code(), Some(1), "{}", describe(&o));
    let v = g.verdict();
    let found =
        v["culprits"].as_array().unwrap().iter().any(|c| {
            c["kind"] == "lock" && c["name"].as_str().unwrap().contains("contended_update")
        });
    assert!(found, "{}", describe(&o));
}

#[test]
fn tail_latency_regression_flags_p99_but_not_p50() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\", \"latency\"]");
    let o = g.cmd("gate", "latency", &[]);
    assert_eq!(o.status.code(), Some(1), "{}", describe(&o));
    let v = g.verdict();
    let regressed = |kind: &str| {
        v["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == kind && f["outcome"] == "regressed")
    };
    assert!(regressed("latency_p99"), "{}", describe(&o));
    assert!(!regressed("latency_p50"), "{}", describe(&o));
}

#[test]
fn separate_run_compare_report_steps_agree_with_gate() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\"]");
    assert_eq!(g.cmd("run", "cpu", &[]).status.code(), Some(0));
    let mut c = Command::cargo_bin("blamegraph").unwrap();
    c.current_dir(g.dir.path())
        .args(["compare", "--base", "out", "--head", "out", "--out", "out"]);
    assert_eq!(c.output().unwrap().status.code(), Some(1));
    let mut r = Command::cargo_bin("blamegraph").unwrap();
    r.current_dir(g.dir.path()).args(["report", "out"]);
    assert_eq!(r.output().unwrap().status.code(), Some(0));
}

#[test]
fn failure_modes_with_real_perf() {
    if !enabled() {
        return;
    }
    let g = Gate::new("[\"cpu\"]");
    // Command not found.
    let mut c = Command::cargo_bin("blamegraph").unwrap();
    c.current_dir(g.dir.path())
        .args(["run", "--base", "no-such-program-xyz", "--head", "true"]);
    assert_eq!(c.output().unwrap().status.code(), Some(2));
    // perf missing.
    let empty = g.dir.path().join("emptybin");
    std::fs::create_dir_all(&empty).unwrap();
    let mut c = Command::cargo_bin("blamegraph").unwrap();
    c.current_dir(g.dir.path()).env("PATH", &empty).args([
        "run",
        "--base",
        "/bin/true",
        "--head",
        "/bin/true",
    ]);
    assert_eq!(c.output().unwrap().status.code(), Some(3));
    // Empty profile: a program that exits immediately yields no samples.
    let mut c = Command::cargo_bin("blamegraph").unwrap();
    c.current_dir(g.dir.path())
        .args(["run", "--base", "/bin/true", "--head", "/bin/true"]);
    assert_eq!(c.output().unwrap().status.code(), Some(3));
}
