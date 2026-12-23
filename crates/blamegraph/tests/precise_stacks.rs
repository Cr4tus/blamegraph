//! End-to-end tests of the callgrind metric, the stack quality check and `doctor`, with real
//! perf, valgrind and gcc. They run only with `BLAMEGRAPH_E2E=1` (see `make e2e`); each test
//! prints a skip notice and passes otherwise, or when valgrind or gcc is missing.

use std::path::{Path, PathBuf};

use assert_cmd::Command;

fn enabled() -> bool {
    if std::env::var_os("BLAMEGRAPH_E2E").is_none() {
        eprintln!("SKIPPED: set BLAMEGRAPH_E2E=1 on Linux with perf to run the end-to-end tests");
        return false;
    }
    true
}

fn have(program: &str) -> bool {
    std::process::Command::new(program)
        .arg("--version")
        .output()
        .is_ok()
}

fn testbed() -> PathBuf {
    std::env::var_os("BLAMEGRAPH_TESTBED").map_or_else(
        || {
            std::env::var_os("CARGO_TARGET_DIR")
                .map_or_else(
                    || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
                    PathBuf::from,
                )
                .join("release/testbed")
        },
        PathBuf::from,
    )
}

fn describe(o: &std::process::Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

struct Gate {
    dir: tempfile::TempDir,
}

impl Gate {
    fn new(config: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("blamegraph.toml"), config).unwrap();
        Self { dir }
    }

    fn gate(&self, base: &str, head: &str) -> std::process::Output {
        Command::cargo_bin("blamegraph")
            .unwrap()
            .current_dir(self.dir.path())
            .args(["gate", "--base", base, "--head", head, "--out", "out"])
            .output()
            .unwrap()
    }

    fn verdict(&self) -> serde_json::Value {
        let t = std::fs::read_to_string(self.dir.path().join("out/verdict.json")).unwrap();
        serde_json::from_str(&t).unwrap()
    }
}

const CALLGRIND: &str = "[run]\nruns = 3\nwarmup = 0\nmetrics = [\"instructions\"]\n\
                         instructions_source = \"callgrind\"\n";

fn ir(pct: u32, variant: &str) -> String {
    format!("{} ir:{pct} {variant}", testbed().display())
}

#[test]
fn callgrind_finds_a_four_percent_regression_with_three_runs() {
    if !enabled() || !have("valgrind") {
        return;
    }
    let g = Gate::new(CALLGRIND);
    let o = g.gate(&ir(0, "base"), &ir(4, "head"));
    assert_eq!(o.status.code(), Some(1), "{}", describe(&o));
    let v = g.verdict();
    assert_eq!(v["deterministic"], true);
    let top = &v["culprits"][0];
    assert_eq!(top["kind"], "instr_self");
    assert!(top["name"].as_str().unwrap().contains("hot_loop"), "{top}");
    // 4% of hot_loop's instructions, exactly. The absolute count depends on the architecture
    // (4 per loop iteration on aarch64, more on x86_64), so compare the ratio.
    let rel = top["shift"].as_f64().unwrap() / top["base_median"].as_f64().unwrap();
    assert!((rel - 0.04).abs() < 0.0005, "{rel}");
}

#[test]
fn callgrind_control_passes() {
    if !enabled() || !have("valgrind") {
        return;
    }
    let g = Gate::new(CALLGRIND);
    let o = g.gate(&ir(0, "base"), &ir(0, "head"));
    assert_eq!(o.status.code(), Some(0), "{}", describe(&o));
}

/// Builds `stackbed.c` as `<dir>/sb-<fp|nofp>-<g|nog>`.
fn build_stackbed(dir: &Path, fp: bool, debug: bool) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stackbed/stackbed.c");
    let out = dir.join(format!(
        "sb-{}-{}",
        if fp { "fp" } else { "nofp" },
        if debug { "g" } else { "nog" }
    ));
    let mut c = std::process::Command::new("gcc");
    c.arg("-O2")
        .arg(if fp {
            "-fno-omit-frame-pointer"
        } else {
            "-fomit-frame-pointer"
        })
        .arg("-o")
        .arg(&out)
        .arg(src);
    if debug {
        c.arg("-g");
    }
    assert!(c.status().unwrap().success(), "gcc failed");
    out
}

fn cpu_config(call_graph: &str) -> String {
    format!(
        "[run]\nruns = 4\nwarmup = 0\nmetrics = [\"cpu\"]\ncall_graph = \"{call_graph}\"\n\
         [stats]\nmin_runs = 3\n"
    )
}

#[test]
fn stack_quality_check_separates_good_and_bad_builds() {
    if !enabled() || !have("gcc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let good = build_stackbed(tmp.path(), true, true);
    let bad = build_stackbed(tmp.path(), false, true);
    let cmd = |p: &Path| p.display().to_string();

    // Frame pointers: complete stacks, no warning.
    let g = Gate::new(&cpu_config("fp"));
    let o = g.gate(&cmd(&good), &cmd(&good));
    let v = g.verdict();
    assert_eq!(v["stack_quality"]["grade"], "good", "{}", describe(&o));
    assert!(v["warnings"].as_array().unwrap().is_empty());

    // No frame pointers: unusable stacks make a pass inconclusive and name the fix.
    let g = Gate::new(&cpu_config("fp"));
    let o = g.gate(&cmd(&bad), &cmd(&bad));
    let v = g.verdict();
    assert_eq!(v["stack_quality"]["grade"], "poor", "{}", describe(&o));
    assert_ne!(o.status.code(), Some(0), "{}", describe(&o));
    let w = v["warnings"][0].as_str().unwrap();
    assert!(w.contains("force-frame-pointers=yes") && w.contains("-fno-omit-frame-pointer"));

    // DWARF unwinding recovers the stacks of the same binary.
    let g = Gate::new(&cpu_config("dwarf"));
    let o = g.gate(&cmd(&bad), &cmd(&bad));
    assert_eq!(
        g.verdict()["stack_quality"]["grade"],
        "good",
        "{}",
        describe(&o)
    );

    // auto notices and switches by itself.
    let g = Gate::new(&cpu_config("auto"));
    let o = g.gate(&cmd(&bad), &cmd(&bad));
    assert_eq!(
        g.verdict()["stack_quality"]["grade"],
        "good",
        "{}",
        describe(&o)
    );
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("switched to DWARF"),
        "{}",
        describe(&o)
    );
}

#[test]
fn doctor_reports_frame_pointers_of_a_binary() {
    if !enabled() || !have("gcc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    for (fp, debug) in [(true, true), (false, true), (false, false)] {
        let bin = build_stackbed(tmp.path(), fp, debug);
        let o = Command::cargo_bin("blamegraph")
            .unwrap()
            .args(["doctor", "--binary"])
            .arg(&bin)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(text.contains("perf:"), "{text}");
        assert!(
            text.contains("-fno-omit-frame-pointer") != fp,
            "fp={fp}\n{text}"
        );
        assert!(text.contains("no .debug_info") != debug, "{text}");
    }
}
