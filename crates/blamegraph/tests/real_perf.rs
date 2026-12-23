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
    // Identical code under 50 to 150 percent noise is still flagged by chance at about the
    // significance level (5 percent per gate run, measured by simulation and seen once on a
    // hosted runner). A gate that flags it every time is broken, so allow up to three tries:
    // chance alone fails all three with probability 0.01 percent.
    let mut last = String::new();
    for _ in 0..3 {
        let g = Gate::new("[\"cpu\"]");
        let o = g.cmd("gate", "noisy", &[]);
        if matches!(o.status.code(), Some(0 | 4)) {
            return;
        }
        last = describe(&o);
    }
    panic!("the noisy control was flagged three times in a row:\n{last}");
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

// ---- allocation coverage: programs the LD_PRELOAD shim cannot see ----

/// Builds a C program from `tests/c` with `cc` and `args`; `None` (with a notice) if the
/// compiler is missing.
fn build_c(dir: &Path, cc: &str, out: &str, args: &[&str]) -> Option<PathBuf> {
    let exe = dir.join(out);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/spin.c");
    match std::process::Command::new(cc)
        .args(["-O1", "-g", "-o"])
        .arg(&exe)
        .arg(src)
        .args(args)
        .output()
    {
        Ok(o) if o.status.success() => Some(exe),
        Ok(o) => {
            eprintln!(
                "SKIPPED: {cc} cannot build this: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            None
        }
        Err(_) => {
            eprintln!("SKIPPED: {cc} is not installed");
            None
        }
    }
}

fn gate_with(
    dir: &Path,
    metrics: &str,
    base: &str,
    head: &str,
    extra: &[&str],
) -> std::process::Output {
    std::fs::write(
        dir.join("blamegraph.toml"),
        format!(
            "[run]\nruns = 5\nwarmup = 0\nmetrics = {metrics}\ncall_graph = \"dwarf\"\n\
             [filter]\nexclude = [\"[unknown]\"]\n"
        ),
    )
    .unwrap();
    let mut c = Command::cargo_bin("blamegraph").unwrap();
    c.current_dir(dir)
        .env(
            "BLAMEGRAPH_SHIM",
            target_dir().join("libblamegraph_shim.so"),
        )
        .args(["gate", "--base", base, "--head", head, "--out", "out"])
        .args(extra);
    c.output().unwrap()
}

fn verdict_notes(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join("out/verdict.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["notes"]
        .as_array()
        .map(|a| a.iter().map(|n| n.as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

#[test]
fn static_glibc_program_says_why_allocations_are_missing() {
    if !enabled() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let Some(exe) = build_c(dir.path(), "cc", "spin-static", &["-static"]) else {
        return;
    };
    let e = exe.display();
    let o = gate_with(
        dir.path(),
        "[\"cpu\", \"alloc\"]",
        &format!("{e} base"),
        &format!("{e} head"),
        &[],
    );
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("allocation metric unavailable: the program is statically linked (glibc)"),
        "{}",
        describe(&o)
    );
    assert!(
        err.contains("blamegraph_alloc.c"),
        "the message must say how to fix it: {err}"
    );
    let notes = verdict_notes(dir.path());
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("allocation metric unavailable")),
        "the verdict must carry the reason: {notes:?}"
    );
    let md = std::fs::read_to_string(dir.path().join("out/report.md")).unwrap_or_default();
    assert!(
        md.is_empty() || md.contains("allocation metric unavailable"),
        "{md}"
    );
    // No zeros pretending to be a measurement.
    let run = std::fs::read_dir(dir.path().join("out/head"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(!run.join("alloc_count.folded").exists());
}

#[test]
fn static_c_program_with_the_c_recorder_is_measured() {
    if !enabled() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let rec =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../blamegraph-alloc/c/blamegraph_alloc.c");
    let Some(exe) = build_c(
        dir.path(),
        "cc",
        "spin-recorded",
        &[
            "-static",
            "-pthread",
            rec.to_str().unwrap(),
            "-Wl,--wrap=malloc,--wrap=calloc,--wrap=realloc,--wrap=free",
            "-Wl,--wrap=posix_memalign,--wrap=aligned_alloc,--wrap=memalign",
        ],
    ) else {
        return;
    };
    let e = exe.display();
    let o = gate_with(
        dir.path(),
        "[\"cpu\", \"alloc\"]",
        &format!("{e} base"),
        &format!("{e} head"),
        &[],
    );
    assert_eq!(o.status.code(), Some(1), "{}", describe(&o));
    let v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("out/verdict.json")).unwrap(),
    )
    .unwrap();
    let found =
        v["culprits"].as_array().unwrap().iter().any(|c| {
            c["kind"] == "alloc_count" && c["name"].as_str().unwrap().contains("build_index")
        });
    assert!(found, "{}", describe(&o));
}

/// Builds the `regress` example of `blamegraph-alloc` for the musl target (release).
fn musl_regress() -> Option<PathBuf> {
    let target = format!("{}-unknown-linux-musl", std::env::consts::ARCH);
    let o = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args([
            "build",
            "--release",
            "-q",
            "-p",
            "blamegraph-alloc",
            "--example",
            "regress",
            "--target",
            &target,
        ])
        .output()
        .unwrap();
    if !o.status.success() {
        eprintln!(
            "SKIPPED: cannot build for {target}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        return None;
    }
    let base = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    Some(base.join(target).join("release/examples/regress"))
}

#[test]
fn static_musl_rust_regression_is_caught_through_blamegraph_alloc() {
    if !enabled() {
        return;
    }
    let Some(exe) = musl_regress() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let e = exe.display();
    // The shim cannot see this binary; blamegraph-alloc inside it can.
    let o = gate_with(
        dir.path(),
        "[\"cpu\", \"alloc\"]",
        &format!("{e} base 100000000"),
        &format!("{e} head 100000000"),
        &[],
    );
    assert_eq!(o.status.code(), Some(1), "{}", describe(&o));
    assert!(
        !String::from_utf8_lossy(&o.stderr).contains("allocation metric"),
        "{}",
        describe(&o)
    );
    let v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("out/verdict.json")).unwrap(),
    )
    .unwrap();
    let found =
        v["culprits"].as_array().unwrap().iter().any(|c| {
            c["kind"] == "alloc_count" && c["name"].as_str().unwrap().contains("build_index")
        });
    assert!(found, "{}", describe(&o));
}

#[test]
fn go_style_allocation_profiles_feed_the_alloc_metric() {
    if !enabled() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let tb = testbed();
    // Stands in for a Go binary: burns CPU like the testbed, then writes a real Go `allocs`
    // profile (captured with examples/go/main.go) to the path blamegraph provides.
    let script = dir.path().join("app.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n{} cpu \"$1\" >/dev/null\nif [ -n \"$BLAMEGRAPH_ALLOC_PROFILE\" ]; then cp {}/go-allocs-\"$1\".pb.gz \"$BLAMEGRAPH_ALLOC_PROFILE\"; fi\n",
            tb.display(),
            fixtures.display()
        ),
    )
    .unwrap();
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&script)
        .status()
        .unwrap();
    let s = script.display();
    let profile = dir.path().join("profile.pb.gz");
    let o = gate_with(
        dir.path(),
        "[\"cpu\", \"alloc\"]",
        &format!("{s} base"),
        &format!("{s} head"),
        &["--alloc-profile", profile.to_str().unwrap()],
    );
    let v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("out/verdict.json")).unwrap(),
    )
    .unwrap();
    let found = v["findings"].as_array().unwrap().iter().any(|f| {
        f["kind"] == "alloc_count" && f["name"].as_str().unwrap().contains("main.buildIndex")
    });
    assert!(found, "{}", describe(&o));
}

#[test]
fn program_with_statically_linked_jemalloc_is_reported_as_partial() {
    if !enabled() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let Some(exe) = build_c(
        dir.path(),
        "cc",
        "spin-jemalloc",
        &[
            "-Wl,-Bstatic",
            "-ljemalloc",
            "-Wl,-Bdynamic",
            "-lpthread",
            "-lstdc++",
            "-lm",
            "-ldl",
        ],
    ) else {
        return;
    };
    let e = exe.display();
    let o = gate_with(
        dir.path(),
        "[\"cpu\", \"alloc\"]",
        &format!("{e} base"),
        &format!("{e} head"),
        &[],
    );
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("allocation metric partial: the program embeds"),
        "{}",
        describe(&o)
    );
}
