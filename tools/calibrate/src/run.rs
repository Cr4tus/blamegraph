//! The harness: runs many `blamegraph gate` comparisons and records one line per trial.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::model::{Kind, Trial};

/// Settings of one harness invocation.
pub struct Settings {
    /// Path of the `blamegraph` binary.
    pub blamegraph: PathBuf,
    /// Path of the `testbed` binary.
    pub testbed: PathBuf,
    /// Path of `libblamegraph_shim.so`, for the alloc metric.
    pub shim: Option<PathBuf>,
    /// Runner label.
    pub runner: String,
    /// Job identifier.
    pub job: String,
    /// Output directory (receives `trials.jsonl`).
    pub out: PathBuf,
    /// Time budget of the A/A phase.
    pub aa_budget: Duration,
    /// Time budget of the power phase.
    pub power_budget: Duration,
    /// Workload scales for the cpu A/A scenario.
    pub scales: Vec<f64>,
    /// Effects of the power sweep.
    pub effects: Vec<f64>,
    /// Include the lock scenario.
    pub lock: bool,
}

/// One kind of trial, repeated round-robin.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// A/A or power.
    pub kind: Kind,
    /// Scenario name.
    pub scenario: String,
    /// Workload scale.
    pub scale: f64,
    /// Injected slowdown.
    pub effect: f64,
    /// `default` or `sensitive`.
    pub config: String,
    /// Metric groups.
    pub metrics: Vec<String>,
}

fn cell(kind: Kind, scenario: &str, scale: f64, effect: f64, config: &str, m: &[&str]) -> Cell {
    Cell {
        kind,
        scenario: scenario.into(),
        scale,
        effect,
        config: config.into(),
        metrics: m.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// A/A cells: cpu at every scale (default and sensitive thresholds), plus alloc, latency and
/// optionally lock.
pub fn aa_cells(scales: &[f64], lock: bool) -> Vec<Cell> {
    let mut v: Vec<Cell> = scales
        .iter()
        .map(|s| cell(Kind::Aa, "cpu", *s, 0.0, "default", &["cpu"]))
        .collect();
    // The sensitive thresholds (2 percent) are only worth proposing if A/A stays quiet with them.
    v.extend(
        scales
            .iter()
            .map(|s| cell(Kind::Aa, "cpu", *s, 0.0, "sensitive", &["cpu"])),
    );
    v.push(cell(
        Kind::Aa,
        "alloc",
        1.0,
        0.0,
        "default",
        &["cpu", "alloc"],
    ));
    v.push(cell(Kind::Aa, "latency", 1.0, 0.0, "default", &["latency"]));
    if lock {
        v.push(cell(Kind::Aa, "lock", 1.0, 0.0, "default", &["lock"]));
    }
    v
}

/// Power cells: every effect at default and at sensitive thresholds.
pub fn power_cells(effects: &[f64]) -> Vec<Cell> {
    let mut v = Vec::new();
    for cfg in ["default", "sensitive"] {
        for e in effects {
            v.push(cell(Kind::Power, "cpu", 1.0, *e, cfg, &["cpu"]));
        }
    }
    v
}

/// Config file text for a threshold set. `default` is the empty file: production defaults.
pub fn config_text(config: &str) -> &'static str {
    match config {
        "sensitive" => {
            "[thresholds.wall]\nmin_rel = 0.02\nmin_abs = 0.002\n\
             [thresholds.cpu]\nmin_rel = 0.02\nmin_abs = 0.002\n"
        }
        _ => "",
    }
}

/// Reads a gate verdict and exit code into the fields of a trial.
pub fn parse_verdict(exit_code: i32, verdict: Option<&Value>) -> VerdictFields {
    let status = match exit_code {
        0 => "pass",
        1 => "regression",
        4 => "inconclusive",
        _ => "error",
    };
    let mut f = VerdictFields {
        status: status.to_owned(),
        ..VerdictFields::default()
    };
    let Some(v) = verdict else {
        if status != "error" {
            f.status = "error".to_owned();
            f.error = Some("verdict.json missing".to_owned());
        }
        return f;
    };
    if let Some(items) = v["findings"].as_array() {
        for it in items.iter().filter(|i| i["outcome"] == "regressed") {
            if let Some(k) = it["kind"].as_str()
                && !f.regressed_kinds.iter().any(|x| x == k)
            {
                f.regressed_kinds.push(k.to_owned());
            }
        }
    }
    f.hot_loop_found = v["culprits"].as_array().is_some_and(|c| {
        c.iter()
            .any(|c| c["name"].as_str().is_some_and(|n| n.contains("hot_loop")))
    });
    f.cv_base = v["noise"]["cv_base"].as_f64().unwrap_or(0.0);
    f.cv_head = v["noise"]["cv_head"].as_f64().unwrap_or(0.0);
    f
}

/// Fields taken from a verdict.
#[derive(Debug, Default, PartialEq)]
pub struct VerdictFields {
    /// Status string.
    pub status: String,
    /// Regressed metric kinds.
    pub regressed_kinds: Vec<String>,
    /// Whether `hot_loop` was named a culprit.
    pub hot_loop_found: bool,
    /// Base wall CV.
    pub cv_base: f64,
    /// Head wall CV.
    pub cv_head: f64,
    /// Error text.
    pub error: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn trial_once(s: &Settings, c: &Cell, work: &Path) -> Trial {
    let out = work.join("out");
    let _ = std::fs::remove_dir_all(&out);
    let cfg = work.join(format!("{}.toml", c.config));
    let _ = std::fs::write(&cfg, config_text(&c.config));
    let tb = s.testbed.display();
    // A/A runs the base variant on both sides: the same binary and the same code path.
    let head_variant = if c.kind == Kind::Power {
        "head"
    } else {
        "base"
    };
    let mut cmd = Command::new(&s.blamegraph);
    cmd.args(["gate", "--base", &format!("{tb} {} base", c.scenario)])
        .args(["--head", &format!("{tb} {} {head_variant}", c.scenario)])
        .args(["--metrics", &c.metrics.join(",")])
        .arg("--out")
        .arg(&out)
        .arg("--config")
        .arg(&cfg)
        .env("TESTBED_SCALE", c.scale.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if c.kind == Kind::Power {
        cmd.env("TESTBED_HEAD_FACTOR", (1.0 + c.effect).to_string());
    }
    if let Some(shim) = &s.shim {
        cmd.env("BLAMEGRAPH_SHIM", shim);
    }
    let ts = now();
    let t0 = Instant::now();
    let res = cmd.output();
    let duration_s = t0.elapsed().as_secs_f64();
    let (code, stderr) = match res {
        Ok(o) => (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        ),
        Err(e) => (-1, e.to_string()),
    };
    let verdict = std::fs::read_to_string(out.join("verdict.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let mut f = parse_verdict(code, verdict.as_ref());
    if f.status == "error" && f.error.is_none() {
        f.error = Some(
            stderr
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .chars()
                .take(200)
                .collect(),
        );
    }
    let _ = std::fs::remove_dir_all(&out);
    Trial {
        runner: s.runner.clone(),
        job: s.job.clone(),
        ts,
        kind: c.kind,
        scenario: c.scenario.clone(),
        scale: c.scale,
        effect: c.effect,
        config: c.config.clone(),
        metrics: c.metrics.clone(),
        status: f.status,
        exit_code: code,
        regressed_kinds: f.regressed_kinds,
        hot_loop_found: f.hot_loop_found,
        cv_base: f.cv_base,
        cv_head: f.cv_head,
        duration_s,
        error: f.error,
    }
}

fn phase(s: &Settings, cells: &[Cell], budget: Duration, work: &Path, log: &mut std::fs::File) {
    let start = Instant::now();
    let mut i = 0;
    while !cells.is_empty() && start.elapsed() < budget {
        let c = &cells[i % cells.len()];
        i += 1;
        let t = trial_once(s, c, work);
        if let Ok(line) = serde_json::to_string(&t) {
            let _ = writeln!(log, "{line}");
            let _ = log.flush();
        }
        eprintln!(
            "{} {} scale={} effect={} {} -> {} ({:.1}s)",
            s.runner, c.scenario, c.scale, c.effect, c.config, t.status, t.duration_s
        );
    }
}

/// Runs the A/A phase then the power phase. A lock trial that errors drops the lock cell.
pub fn run(s: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(&s.out)?;
    let work = s.out.join("work");
    std::fs::create_dir_all(&work)?;
    let mut log = std::fs::File::options()
        .create(true)
        .append(true)
        .open(s.out.join("trials.jsonl"))?;
    let mut aa = aa_cells(&s.scales, false);
    if s.lock {
        let lock = cell(Kind::Aa, "lock", 1.0, 0.0, "default", &["lock"]);
        let t = trial_once(s, &lock, &work);
        eprintln!("lock availability check: {}", t.status);
        if t.status != "error" {
            aa.push(lock);
        } else if let Ok(line) = serde_json::to_string(&t) {
            let _ = writeln!(log, "{line}");
        }
    }
    phase(s, &aa, s.aa_budget, &work, &mut log);
    phase(s, &power_cells(&s.effects), s.power_budget, &work, &mut log);
    let _ = std::fs::remove_dir_all(&work);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cells_cover_scales_and_effects() {
        let a = aa_cells(&[0.25, 1.0, 4.0], true);
        assert_eq!(a.len(), 9);
        assert_eq!(a.iter().filter(|c| c.config == "sensitive").count(), 3);
        assert!(a.iter().all(|c| c.kind == Kind::Aa && c.effect == 0.0));
        assert_eq!(aa_cells(&[1.0], false).len(), 4);
        let p = power_cells(&[0.02, 0.05]);
        assert_eq!(p.len(), 4);
        assert_eq!(p[0].config, "default");
        assert_eq!(p[3].config, "sensitive");
    }

    #[test]
    fn default_config_is_empty_and_sensitive_lowers_thresholds() {
        assert_eq!(config_text("default"), "");
        assert!(config_text("sensitive").contains("min_rel = 0.02"));
    }

    #[test]
    fn verdict_fields_are_extracted() {
        let v = json!({
            "findings": [
                {"kind": "wall", "outcome": "regressed"},
                {"kind": "cpu_self", "outcome": "regressed"},
                {"kind": "cpu_inclusive", "outcome": "regressed"},
                {"kind": "cpu_self", "outcome": "regressed"},
                {"kind": "alloc_bytes", "outcome": "fluctuation"}
            ],
            "culprits": [{"name": "testbed::hot_loop"}],
            "noise": {"cv_base": 0.05, "cv_head": 0.01}
        });
        let f = parse_verdict(1, Some(&v));
        assert_eq!(f.status, "regression");
        assert_eq!(f.regressed_kinds, ["wall", "cpu_self", "cpu_inclusive"]);
        assert!(f.hot_loop_found);
        assert_eq!((f.cv_base, f.cv_head), (0.05, 0.01));
    }

    #[test]
    fn exit_codes_map_to_status() {
        for (code, want) in [
            (0, "pass"),
            (4, "inconclusive"),
            (3, "error"),
            (2, "error"),
            (-1, "error"),
        ] {
            let v = json!({"findings": [], "culprits": [], "noise": {}});
            assert_eq!(parse_verdict(code, Some(&v)).status, want);
        }
    }

    #[test]
    fn missing_verdict_on_a_clean_exit_is_an_error() {
        let f = parse_verdict(0, None);
        assert_eq!(f.status, "error");
        assert!(f.error.is_some());
    }
}
