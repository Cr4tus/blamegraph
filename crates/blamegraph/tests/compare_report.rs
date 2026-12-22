mod common;

use assert_cmd::Command;
use common::{BASE, HEAD_SLOW, write_group};
use predicates::prelude::*;

fn bg() -> Command {
    let mut c = Command::cargo_bin("blamegraph").unwrap();
    c.env_remove("NO_COLOR");
    c
}

fn dirs(
    head: &[(&str, f64)],
    n: usize,
) -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let (b, h) = (t.path().join("base"), t.path().join("head"));
    write_group(&b, 1, n, &BASE);
    write_group(&h, 2, n, head);
    (t, b, h)
}

#[test]
fn regression_exits_1_and_names_the_culprit() {
    let (t, b, h) = dirs(&HEAD_SLOW, 10);
    bg().args(["compare", "--base"])
        .arg(&b)
        .arg("--head")
        .arg(&h)
        .arg("--out")
        .arg(t.path().join("out"))
        .assert()
        .code(1)
        .stdout(predicate::str::contains("REGRESSION").and(predicate::str::contains("hot_loop")));
    assert!(t.path().join("out/verdict.json").is_file());
}

#[test]
fn identical_runs_exit_0() {
    let (t, b, h) = dirs(&BASE, 10);
    bg().args(["compare", "--base"])
        .arg(&b)
        .arg("--head")
        .arg(&h)
        .arg("--out")
        .arg(t.path().join("out"))
        .assert()
        .code(0)
        .stdout(predicate::str::contains("PASS"));
}

#[test]
fn too_few_runs_exit_4() {
    let (t, b, h) = dirs(&HEAD_SLOW, 3);
    bg().args(["compare", "--base"])
        .arg(&b)
        .arg("--head")
        .arg(&h)
        .arg("--out")
        .arg(t.path().join("out"))
        .assert()
        .code(4)
        .stdout(predicate::str::contains("INCONCLUSIVE"));
}

#[test]
fn missing_directory_exits_2_with_a_fix() {
    let t = tempfile::tempdir().unwrap();
    bg().args(["compare", "--base", "/nonexistent-dir", "--head"])
        .arg(t.path())
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not a directory"));
}

#[test]
fn bad_config_exits_2() {
    let (t, b, h) = dirs(&BASE, 5);
    let cfg = t.path().join("bad.toml");
    std::fs::write(&cfg, "[stats]\nfdr = 7\n").unwrap();
    bg().args(["compare", "--base"])
        .arg(&b)
        .arg("--head")
        .arg(&h)
        .arg("-c")
        .arg(&cfg)
        .arg("--out")
        .arg(t.path().join("out"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains("stats.fdr"));
}

#[test]
fn json_flag_prints_a_verdict() {
    let (t, b, h) = dirs(&HEAD_SLOW, 10);
    let out = bg()
        .args(["--json", "compare", "--base"])
        .arg(&b)
        .arg("--head")
        .arg(&h)
        .arg("--out")
        .arg(t.path().join("out"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["status"], "regression");
    assert_eq!(v["culprits"][0]["name"], "hot_loop");
}

#[test]
fn seed_is_echoed_and_results_are_reproducible() {
    let (t, b, h) = dirs(&HEAD_SLOW, 10);
    let run = |name: &str| {
        let out = t.path().join(name);
        bg().args(["compare", "--seed", "42", "--base"])
            .arg(&b)
            .arg("--head")
            .arg(&h)
            .arg("--out")
            .arg(&out)
            .assert()
            .code(1);
        std::fs::read_to_string(out.join("verdict.json")).unwrap()
    };
    let (a, b2) = (run("o1"), run("o2"));
    assert_eq!(a, b2);
    assert!(a.contains("\"seed\": 42"));
}

#[test]
fn report_writes_markdown_sarif_and_svg() {
    let (t, b, h) = dirs(&HEAD_SLOW, 10);
    let out = t.path().join("out");
    bg().args(["compare", "--base"])
        .arg(&b)
        .arg("--head")
        .arg(&h)
        .arg("--out")
        .arg(&out)
        .assert()
        .code(1);
    bg().arg("report").arg(&out).assert().success();
    let md = std::fs::read_to_string(out.join("report.md")).unwrap();
    assert!(md.starts_with("<!-- blamegraph -->") && md.contains("hot_loop"));
    let sarif: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("report.sarif")).unwrap()).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    let svg = std::fs::read_to_string(out.join("diff.svg")).unwrap();
    assert!(svg.contains("<svg") && svg.contains("hot_loop"));
}

#[test]
fn report_rejects_unknown_format_and_missing_verdict() {
    let t = tempfile::tempdir().unwrap();
    bg().arg("report")
        .arg(t.path())
        .assert()
        .code(2)
        .stderr(predicate::str::contains("verdict.json"));
    bg().args(["report", "--formats", "pdf"])
        .arg(t.path())
        .assert()
        .code(2);
}

#[test]
fn help_documents_exit_codes() {
    bg().arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("inconclusive"));
}

#[test]
fn no_color_output_has_no_escape_codes() {
    let (t, b, h) = dirs(&HEAD_SLOW, 10);
    let out = bg()
        .env("NO_COLOR", "1")
        .args(["compare", "--base"])
        .arg(&b)
        .arg("--head")
        .arg(&h)
        .arg("--out")
        .arg(t.path().join("out"))
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&out.stdout).contains('\x1b'));
}

#[test]
fn baseline_mode_uses_head_runs_of_a_stored_result() {
    let t = tempfile::tempdir().unwrap();
    let stored = t.path().join("stored");
    write_group(&stored.join("head"), 1, 10, &BASE);
    let h = t.path().join("h");
    write_group(&h, 2, 10, &HEAD_SLOW);
    bg().args(["compare", "--baseline", "--base"])
        .arg(&stored)
        .arg("--head")
        .arg(&h)
        .arg("--out")
        .arg(t.path().join("out"))
        .assert()
        .code(1);
}
