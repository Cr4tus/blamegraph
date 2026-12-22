//! Records written by `calibrate run` and read by `calibrate report`.

use serde::{Deserialize, Serialize};

/// What a trial measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Identical code on both sides; any regression is a false positive.
    Aa,
    /// An injected slowdown of `hot_loop`; a regression naming it is a detection.
    Power,
}

/// One `blamegraph gate` invocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trial {
    /// Runner label, for example `ubuntu-latest`.
    pub runner: String,
    /// Identifies the workflow job, so trials of one job can be grouped.
    pub job: String,
    /// Start time, seconds since the Unix epoch.
    pub ts: u64,
    /// A/A or power trial.
    pub kind: Kind,
    /// Testbed scenario.
    pub scenario: String,
    /// Workload scale (`TESTBED_SCALE`).
    pub scale: f64,
    /// Injected relative slowdown of `hot_loop` (0.05 is 5 percent); 0 for A/A.
    pub effect: f64,
    /// Threshold set: `default` or `sensitive`.
    pub config: String,
    /// Metric groups collected (`cpu`, `alloc`, `latency`, `lock`).
    pub metrics: Vec<String>,
    /// `pass`, `regression`, `inconclusive` or `error`.
    pub status: String,
    /// Exit code of the gate.
    pub exit_code: i32,
    /// Metric kinds with a regressed finding (`wall`, `cpu_self`, `alloc_bytes`, ...).
    pub regressed_kinds: Vec<String>,
    /// Whether a regressed culprit names `hot_loop`.
    pub hot_loop_found: bool,
    /// Wall-time coefficient of variation of base and head.
    pub cv_base: f64,
    /// See `cv_base`.
    pub cv_head: f64,
    /// Seconds the gate took.
    pub duration_s: f64,
    /// Error text for `status == "error"`.
    pub error: Option<String>,
}

impl Trial {
    /// Mean of the two coefficients of variation.
    pub fn cv(&self) -> f64 {
        0.5 * (self.cv_base + self.cv_head)
    }

    /// UTC hour of day, 0 to 23.
    pub fn hour(&self) -> u32 {
        ((self.ts / 3600) % 24) as u32
    }
}

/// Maps a metric kind to the threshold family used in reports.
pub fn family_of(kind: &str) -> &'static str {
    match kind {
        "wall" => "wall",
        "cpu_self" | "cpu_inclusive" => "cpu",
        "alloc_bytes" => "alloc_bytes",
        "alloc_count" => "alloc_count",
        "lock" => "lock",
        k if k.starts_with("latency") => "latency",
        _ => "other",
    }
}

/// Which families a metric group collects. Wall time is always compared.
pub fn families_for(metrics: &[String]) -> Vec<&'static str> {
    let mut f = vec!["wall"];
    for m in metrics {
        match m.as_str() {
            "cpu" => f.push("cpu"),
            "alloc" => {
                f.push("alloc_bytes");
                f.push("alloc_count");
            }
            "lock" => f.push("lock"),
            "latency" => f.push("latency"),
            _ => {}
        }
    }
    f
}

/// What the environment of one runner job offers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    /// Runner label.
    pub runner: String,
    /// Workflow job identifier.
    pub job: String,
    /// Start time, seconds since the Unix epoch.
    pub ts: u64,
    /// `ImageOS` of the runner image.
    pub image_os: String,
    /// `ImageVersion` of the runner image.
    pub image_version: String,
    /// Kernel release.
    pub kernel: String,
    /// CPU architecture.
    pub arch: String,
    /// CPU model name.
    pub cpu_model: String,
    /// Logical CPUs.
    pub cpus: usize,
    /// Whether the CPU reports a hypervisor.
    pub hypervisor: bool,
    /// `kernel.perf_event_paranoid` when the probe ran.
    pub perf_event_paranoid: String,
    /// `perf --version`.
    pub perf_version: String,
    /// Result per event: `ok` or the reason it failed.
    pub events: Vec<EventProbe>,
}

/// Whether one perf event can be counted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventProbe {
    /// Event name.
    pub event: String,
    /// Whether it counted.
    pub ok: bool,
    /// Short reason when it did not.
    pub note: String,
}
