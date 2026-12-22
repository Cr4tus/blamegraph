//! The "build two git refs, then compare" flow, end to end, on temporary git repositories.
//!
//! Most tests use the fake `perf` from `common` and a "program" that is a shell script printing
//! canned `perf script` text, so they run on any machine. `c_program_regression_with_real_perf`
//! compiles a real C program and needs Linux, `perf` and `BLAMEGRAPH_E2E=1`.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command as Std;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use common::{fake_perf_dir, script_text};
use predicates::prelude::*;

const FAST: [(&str, u32); 3] = [
    ("main;parse", 1000),
    ("main;hot_loop", 2000),
    ("main;io", 500),
];
const SLOW: [(&str, u32); 3] = [
    ("main;parse", 1000),
    ("main;hot_loop", 2800),
    ("main;io", 500),
];

/// Builds a script that prints `data.txt` from its work directory.
const BUILD: &str = "printf '#!/bin/sh\\ncat data.txt\\n' > app && chmod +x app";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Std::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, stacks: &[(&str, u32)], msg: &str) {
    std::fs::write(dir.join("data.txt"), script_text(stacks)).unwrap();
    git(dir, &["add", "data.txt"]);
    git(dir, &["commit", "-q", "-m", msg]);
}

struct Fixture {
    root: tempfile::TempDir,
    tmp: tempfile::TempDir,
}

impl Fixture {
    /// Commits: 1 = fast, 2 = slow (regressed), 3 = fast again.
    fn new() -> Self {
        let f = Self {
            root: tempfile::tempdir().unwrap(),
            tmp: tempfile::tempdir().unwrap(),
        };
        git(f.repo(), &["init", "-q", "-b", "main"]);
        std::fs::write(
            f.repo().join("blamegraph.toml"),
            "[run]\nruns = 6\nwarmup = 0\nsample_hz = 1000\n[stats]\nmax_cv = 1000.0\n",
        )
        .unwrap();
        git(f.repo(), &["add", "blamegraph.toml"]);
        commit(f.repo(), &FAST, "fast");
        commit(f.repo(), &SLOW, "slow");
        commit(f.repo(), &FAST, "fast again");
        f
    }

    fn repo(&self) -> &Path {
        self.root.path()
    }

    fn path_env(&self) -> String {
        let bin = fake_perf_dir(self.tmp.path());
        format!("{}:/usr/bin:/bin", bin.display())
    }

    fn cmd_in(&self, dir: &Path) -> Command {
        let mut c = Command::cargo_bin("blamegraph").unwrap();
        c.current_dir(dir)
            .env("PATH", self.path_env())
            // Worktrees go under the temp dir; a private one makes leaks visible.
            .env("TMPDIR", self.tmp.path().join("scratch"))
            .env_remove("NO_COLOR");
        std::fs::create_dir_all(self.tmp.path().join("scratch")).unwrap();
        c
    }

    fn cmd(&self) -> Command {
        self.cmd_in(self.repo())
    }

    fn leftovers(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.tmp.path().join("scratch"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }

    fn assert_clean(&self) {
        assert!(self.leftovers().is_empty(), "{:?}", self.leftovers());
        assert_eq!(git(self.repo(), &["worktree", "list"]).lines().count(), 1);
    }
}

#[test]
fn regression_between_refs_names_hot_loop() {
    let f = Fixture::new();
    std::fs::write(f.repo().join("untracked.txt"), "keep me").unwrap();
    let status_before = git(f.repo(), &["status", "--porcelain"]);
    f.cmd()
        .args(["gate", "--base-ref", "HEAD~2", "--head-ref", "HEAD~1"])
        .args(["--build", BUILD, "--bin", "app", "--out", "out"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("hot_loop"))
        .stderr(predicate::str::contains("building base"))
        .stderr(predicate::str::contains("building head"));
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(f.repo().join("out/verdict.json")).unwrap())
            .unwrap();
    assert!(
        v["culprits"][0]["name"]
            .as_str()
            .unwrap()
            .contains("hot_loop")
    );
    assert!(f.repo().join("out/report.md").is_file());
    f.assert_clean();
    // Only the output directory is new in the user's working tree.
    let mut after: Vec<String> = git(f.repo(), &["status", "--porcelain"])
        .lines()
        .map(String::from)
        .collect();
    let mut want: Vec<String> = status_before.lines().map(String::from).collect();
    want.push("?? out/".into());
    after.sort();
    want.sort();
    assert_eq!(after, want);
    assert_eq!(
        std::fs::read_to_string(f.repo().join("untracked.txt")).unwrap(),
        "keep me"
    );
}

#[test]
fn identical_behaviour_passes_and_head_defaults_to_head() {
    let f = Fixture::new();
    // HEAD (fast again) against HEAD~2 (fast): no regression.
    f.cmd()
        .args(["gate", "--base-ref", "HEAD~2"])
        .args(["--build", BUILD, "--bin", "app", "--out", "out"])
        .assert()
        .code(0);
    f.assert_clean();
}

#[test]
fn settings_can_come_from_the_config_file() {
    let f = Fixture::new();
    let toml = std::fs::read_to_string(f.repo().join("blamegraph.toml")).unwrap();
    std::fs::write(
        f.repo().join("blamegraph.toml"),
        format!(
            "{toml}[build]\ncommand = \"{}\"\nbin = \"app\"\nbase_ref = \"HEAD~2\"\n\
             head_ref = \"HEAD~1\"\n[build.env]\nCC = \"cc\"\n",
            BUILD.replace('\\', "\\\\")
        ),
    )
    .unwrap();
    f.cmd()
        .args(["gate", "--out", "out"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("hot_loop"));
    f.assert_clean();
}

#[test]
fn invalid_build_config_is_a_usage_error() {
    let f = Fixture::new();
    std::fs::write(
        f.repo().join("blamegraph.toml"),
        "[build]\nworkdir = \"../escape\"\n",
    )
    .unwrap();
    f.cmd()
        .args(["gate", "--base-ref", "HEAD~1"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("build.workdir"));
}

#[test]
fn failing_build_exits_3_with_output_and_cleans_up() {
    let f = Fixture::new();
    f.cmd()
        .args(["gate", "--base-ref", "HEAD~1"])
        .args([
            "--build",
            "echo compiler says no >&2; exit 2",
            "--bin",
            "app",
        ])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("base build"))
        .stderr(predicate::str::contains("compiler says no"));
    f.assert_clean();
}

#[test]
fn build_timeout_kills_the_build() {
    let f = Fixture::new();
    let t = Instant::now();
    f.cmd()
        .args(["gate", "--base-ref", "HEAD~1", "--build-timeout", "1"])
        .args(["--build", "sleep 30", "--bin", "app"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("exceeded the 1s limit"));
    assert!(t.elapsed() < Duration::from_secs(20));
    f.assert_clean();
}

#[test]
fn shallow_clone_explains_fetch_depth() {
    let f = Fixture::new();
    let clones = tempfile::tempdir().unwrap();
    let url = format!("file://{}", f.repo().display());
    git(clones.path(), &["clone", "-q", "--depth=1", &url, "c"]);
    f.cmd_in(&clones.path().join("c"))
        .args(["gate", "--base-ref", "HEAD~2"])
        .args(["--build", BUILD, "--bin", "app"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("shallow clone"))
        .stderr(predicate::str::contains("fetch-depth: 0"));
}

#[test]
fn unknown_ref_and_missing_options_exit_2() {
    let f = Fixture::new();
    f.cmd()
        .args(["gate", "--base-ref", "origin/nope"])
        .args(["--build", BUILD, "--bin", "app"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("git fetch origin"));
    f.cmd()
        .args(["gate", "--base-ref", "HEAD~1"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--build"));
    f.cmd()
        .args(["gate", "--build", BUILD, "--bin", "app"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--base-ref"));
    // Outside a repository.
    let plain = tempfile::tempdir().unwrap();
    f.cmd_in(plain.path())
        .env("GIT_CEILING_DIRECTORIES", plain.path().parent().unwrap())
        .args(["gate", "--base-ref", "HEAD~1"])
        .args(["--build", BUILD, "--bin", "app"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not inside a git repository"));
}

#[test]
fn the_cache_dir_skips_rebuilds() {
    let f = Fixture::new();
    let cache = f.tmp.path().join("cache");
    let run = || {
        f.cmd()
            .args(["gate", "--base-ref", "HEAD~2", "--head-ref", "HEAD"])
            .args(["--build", BUILD, "--bin", "app", "--out", "out"])
            .arg("--cache-dir")
            .arg(&cache)
            .assert()
            .code(0)
            .get_output()
            .stderr
            .clone()
    };
    let first = String::from_utf8_lossy(&run()).into_owned();
    assert!(!first.contains("reused cached binary"), "{first}");
    let second = String::from_utf8_lossy(&run()).into_owned();
    assert_eq!(
        second.matches("reused cached binary").count(),
        2,
        "{second}"
    );
    f.assert_clean();
}

#[test]
fn baseline_recorded_from_a_ref_gates_a_later_ref() {
    let f = Fixture::new();
    f.cmd()
        .args(["run", "--head-ref", "HEAD~2"])
        .args(["--build", BUILD, "--bin", "app", "--out", "baseline"])
        .assert()
        .success();
    f.cmd()
        .args(["gate", "--baseline", "baseline", "--head-ref", "HEAD~1"])
        .args(["--build", BUILD, "--bin", "app", "--out", "out"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("hot_loop"));
    f.assert_clean();
}

#[test]
fn program_arguments_env_and_workdir_reach_the_program() {
    let f = Fixture::new();
    let sub = f.repo().join("svc");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(
        sub.join("prog.sh"),
        "#!/bin/sh\n[ \"$MODE\" = fast ] && [ \"$1\" = a ] && [ \"$2\" = 'b c' ] || exit 9\n\
         cat ../data.txt\n",
    )
    .unwrap();
    git(f.repo(), &["add", "svc/prog.sh"]);
    git(f.repo(), &["commit", "-q", "-m", "svc"]);
    std::fs::write(sub.join("note.txt"), "n").unwrap();
    git(f.repo(), &["add", "svc/note.txt"]);
    git(f.repo(), &["commit", "-q", "-m", "note"]);
    f.cmd()
        .args(["gate", "--base-ref", "HEAD~1", "--workdir", "svc"])
        .args(["--build", "chmod +x prog.sh", "--bin", "prog.sh"])
        .args(["--env", "MODE=fast", "--out", "out", "--", "a", "b c"])
        .assert()
        .code(0);
    f.assert_clean();
}

#[test]
fn interrupt_removes_worktrees_and_exits_130() {
    let f = Fixture::new();
    let exe = assert_cmd::cargo::cargo_bin("blamegraph");
    let mut child = Std::new(exe)
        .current_dir(f.repo())
        .env("PATH", f.path_env())
        .env("TMPDIR", f.tmp.path().join("scratch"))
        .args(["gate", "--base-ref", "HEAD~1", "--bin", "app"])
        .args(["--build", "exec sleep 60"])
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::fs::create_dir_all(f.tmp.path().join("scratch")).unwrap();
    // Wait until the first build has started: its log exists.
    let start = Instant::now();
    loop {
        let started = f
            .leftovers()
            .iter()
            .any(|r| r.join("stage/base-build.log").exists());
        if started {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "build never started"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    Std::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(130));
    f.assert_clean();
}

#[test]
fn c_program_regression_with_real_perf() {
    if std::env::var_os("BLAMEGRAPH_E2E").is_none() {
        eprintln!("SKIPPED: set BLAMEGRAPH_E2E=1 on Linux with perf to run this test");
        return;
    }
    let versions = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/c/versions");
    let repo = tempfile::tempdir().unwrap();
    let d = repo.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("blamegraph.toml"), "[run]\nruns = 8\nwarmup = 1\n").unwrap();
    for (file, msg) in [("v1_baseline.c", "v1"), ("v2_regressed.c", "v2")] {
        std::fs::copy(versions.join(file), d.join("main.c")).unwrap();
        git(d, &["add", "main.c", "blamegraph.toml"]);
        git(d, &["commit", "-q", "-m", msg]);
    }
    let out = Command::cargo_bin("blamegraph")
        .unwrap()
        .current_dir(d)
        .args(["gate", "--base-ref", "HEAD~1", "--head-ref", "HEAD"])
        .args([
            "--build",
            "cc -O2 -g -fno-omit-frame-pointer -o app main.c",
            "--bin",
            "app",
            "--out",
            "out",
        ])
        .output()
        .unwrap();
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{text}");
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(d.join("out/verdict.json")).unwrap())
            .unwrap();
    let top = v["culprits"][0]["name"].as_str().unwrap();
    assert!(top.contains("checksum"), "culprit was {top}\n{text}");
    assert_eq!(git(d, &["worktree", "list"]).lines().count(), 1);
}
