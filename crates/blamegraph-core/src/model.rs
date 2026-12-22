//! Data model: what is measured, per run and per metric.

use std::collections::BTreeMap;

use hdrhistogram::Histogram;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::config::Filter;
use crate::folded::Folded;

/// Name used for whole-process metrics (wall time).
pub const PROCESS: &str = "<process>";
/// Name used for latency metrics, which describe all operations together.
pub const OPERATIONS: &str = "<operations>";

/// One thing that can be compared between base and head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricKind {
    /// Wall-clock time of the whole process, in seconds.
    Wall,
    /// CPU time spent in a function itself, in seconds.
    CpuSelf,
    /// CPU time in a function and everything it calls, in seconds.
    CpuInclusive,
    /// Bytes allocated by a function itself.
    AllocBytes,
    /// Number of allocations made by a function itself.
    AllocCount,
    /// Lock-contention events (futex calls) made by a function itself.
    Lock,
    /// Median operation latency in milliseconds.
    LatencyP50,
    /// 95th percentile latency in milliseconds.
    LatencyP95,
    /// 99th percentile latency in milliseconds.
    LatencyP99,
    /// 99.9th percentile latency in milliseconds.
    LatencyP999,
    /// Instructions executed by a function itself.
    InstrSelf,
    /// Instructions executed by a function and everything it calls.
    InstrInclusive,
}

/// Threshold group a metric belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Wall time.
    Wall,
    /// CPU time, self or inclusive.
    Cpu,
    /// Allocated bytes.
    AllocBytes,
    /// Allocation count.
    AllocCount,
    /// Lock contention.
    Lock,
    /// Latency percentiles.
    Latency,
    /// Instruction counts.
    Instructions,
}

impl MetricKind {
    /// Threshold group of this metric.
    pub fn family(self) -> Family {
        match self {
            Self::Wall => Family::Wall,
            Self::CpuSelf | Self::CpuInclusive => Family::Cpu,
            Self::AllocBytes => Family::AllocBytes,
            Self::AllocCount => Family::AllocCount,
            Self::Lock => Family::Lock,
            Self::LatencyP50 | Self::LatencyP95 | Self::LatencyP99 | Self::LatencyP999 => {
                Family::Latency
            }
            Self::InstrSelf | Self::InstrInclusive => Family::Instructions,
        }
    }

    /// Unit of the values, for display.
    pub fn unit(self) -> &'static str {
        match self.family() {
            Family::Wall | Family::Cpu => "s",
            Family::AllocBytes => "B",
            Family::AllocCount => "allocs",
            Family::Lock => "futex calls",
            Family::Latency => "ms",
            Family::Instructions => "instructions",
        }
    }

    /// Short human label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Wall => "wall time",
            Self::CpuSelf => "CPU (self)",
            Self::CpuInclusive => "CPU (inclusive)",
            Self::AllocBytes => "allocated bytes",
            Self::AllocCount => "allocations",
            Self::Lock => "lock contention",
            Self::LatencyP50 => "latency p50",
            Self::LatencyP95 => "latency p95",
            Self::LatencyP99 => "latency p99",
            Self::LatencyP999 => "latency p99.9",
            Self::InstrSelf => "instructions (self)",
            Self::InstrInclusive => "instructions (inclusive)",
        }
    }

    /// Whether the metric is attributed to a function and can name a culprit.
    pub fn is_function_self(self) -> bool {
        matches!(
            self,
            Self::CpuSelf | Self::AllocBytes | Self::AllocCount | Self::Lock | Self::InstrSelf
        )
    }
}

/// A metric kind plus the function (or `<process>`/`<operations>`) it was measured for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MetricId {
    /// What was measured.
    pub kind: MetricKind,
    /// Function name or a pseudo-name.
    pub name: String,
}

impl MetricId {
    /// Creates an id.
    pub fn new(kind: MetricKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
        }
    }
}

/// Instruction counts per function: from `perf` sampling of the `instructions` event or from
/// callgrind.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InstrProfile {
    /// Instructions executed in the function's own code.
    pub self_ir: BTreeMap<String, f64>,
    /// Instructions in the function and everything it calls.
    pub inclusive_ir: BTreeMap<String, f64>,
}

impl InstrProfile {
    /// Converts sampled stacks into instruction counts; every sample stands for `period`
    /// instructions.
    pub fn from_folded(folded: &Folded, period: f64) -> Self {
        let scale =
            |m: BTreeMap<String, u64>| m.into_iter().map(|(k, v)| (k, v as f64 * period)).collect();
        Self {
            self_ir: scale(folded.self_counts()),
            inclusive_ir: scale(folded.inclusive_counts()),
        }
    }

    /// Whether nothing was counted.
    pub fn is_empty(&self) -> bool {
        self.self_ir.is_empty()
    }
}

/// Everything collected in one run of one version.
#[derive(Debug, Clone, Default)]
pub struct RunData {
    /// Wall time of the run in seconds.
    pub wall_secs: f64,
    /// Sampling frequency of `cpu`, used to convert samples to seconds.
    pub sample_hz: f64,
    /// CPU samples by stack.
    pub cpu: Option<Folded>,
    /// Allocation counts by stack.
    pub alloc_count: Option<Folded>,
    /// Allocated bytes by stack.
    pub alloc_bytes: Option<Folded>,
    /// Lock-contention events by stack.
    pub lock: Option<Folded>,
    /// Per-operation latencies in milliseconds.
    pub latencies_ms: Option<Vec<f64>>,
    /// Instruction counts per function.
    pub instr: Option<InstrProfile>,
}

/// Scalar observations of one run, keyed by metric. Absent ids mean zero.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunMetrics {
    /// Observed values.
    pub values: BTreeMap<MetricId, f64>,
}

/// Parses a latency file: either one number per line (milliseconds) or a JSON array of
/// numbers. Blank lines and `#` comments are ignored.
///
/// # Errors
/// Returns [`Error::Parse`] for a value that is not a finite non-negative number.
pub fn parse_latencies(text: &str) -> Result<Vec<f64>, Error> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('[') {
        let v: Vec<f64> = serde_json::from_str(trimmed).map_err(|e| Error::Parse {
            line: e.line(),
            message: e.to_string(),
        })?;
        if let Some(bad) = v.iter().find(|x| !x.is_finite() || **x < 0.0) {
            return Err(Error::Parse {
                line: 1,
                message: format!("invalid latency {bad}"),
            });
        }
        return Ok(v);
    }
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.parse::<f64>() {
            Ok(x) if x.is_finite() && x >= 0.0 => out.push(x),
            _ => {
                return Err(Error::Parse {
                    line: i + 1,
                    message: format!("`{line}` is not a non-negative number"),
                });
            }
        }
    }
    Ok(out)
}

/// Latency percentiles (p50, p95, p99, p99.9) in milliseconds, computed with an
/// HdrHistogram at three significant digits. Returns `None` for no samples.
pub fn latency_percentiles(latencies_ms: &[f64]) -> Option<[f64; 4]> {
    if latencies_ms.is_empty() {
        return None;
    }
    // Record in nanoseconds so sub-millisecond values keep resolution.
    let mut h = Histogram::<u64>::new(3).ok()?;
    for &ms in latencies_ms {
        h.record((ms * 1e6).round() as u64).ok()?;
    }
    let q = |p: f64| h.value_at_quantile(p) as f64 / 1e6;
    Some([q(0.5), q(0.95), q(0.99), q(0.999)])
}

impl RunData {
    /// Reduces the run to scalar observations, applying the function filter.
    pub fn metrics(&self, filter: &Filter) -> RunMetrics {
        let mut values = BTreeMap::new();
        let mut put = |kind: MetricKind, name: &str, v: f64| {
            values.insert(MetricId::new(kind, name), v);
        };
        put(MetricKind::Wall, PROCESS, self.wall_secs);
        let per_hz = if self.sample_hz > 0.0 {
            1.0 / self.sample_hz
        } else {
            0.0
        };
        if let Some(cpu) = &self.cpu {
            for (f, n) in cpu.self_counts() {
                if filter.allows(&f) {
                    put(MetricKind::CpuSelf, &f, n as f64 * per_hz);
                }
            }
            for (f, n) in cpu.inclusive_counts() {
                if filter.allows(&f) {
                    put(MetricKind::CpuInclusive, &f, n as f64 * per_hz);
                }
            }
        }
        for (profile, kind) in [
            (&self.alloc_count, MetricKind::AllocCount),
            (&self.alloc_bytes, MetricKind::AllocBytes),
            (&self.lock, MetricKind::Lock),
        ] {
            if let Some(p) = profile {
                for (f, n) in p.self_counts() {
                    if filter.allows(&f) {
                        put(kind, &f, n as f64);
                    }
                }
            }
        }
        if let Some(p) = &self.instr {
            for (f, v) in &p.self_ir {
                if filter.allows(f) {
                    put(MetricKind::InstrSelf, f, *v);
                }
            }
            for (f, v) in &p.inclusive_ir {
                if filter.allows(f) {
                    put(MetricKind::InstrInclusive, f, *v);
                }
            }
        }
        if let Some(p) = self.latencies_ms.as_deref().and_then(latency_percentiles) {
            for (kind, v) in [
                MetricKind::LatencyP50,
                MetricKind::LatencyP95,
                MetricKind::LatencyP99,
                MetricKind::LatencyP999,
            ]
            .into_iter()
            .zip(p)
            {
                put(kind, OPERATIONS, v);
            }
        }
        RunMetrics { values }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_formats() {
        assert_eq!(
            parse_latencies("1\n2.5\n# c\n\n3\n").unwrap(),
            vec![1.0, 2.5, 3.0]
        );
        assert_eq!(parse_latencies("[1, 2.5]").unwrap(), vec![1.0, 2.5]);
        assert!(parse_latencies("1\nabc\n").is_err());
        assert!(parse_latencies("-1\n").is_err());
        assert!(parse_latencies("[1, -2]").is_err());
        assert!(parse_latencies("[1,").is_err());
        assert!(parse_latencies("").unwrap().is_empty());
    }

    #[test]
    fn percentiles_of_uniform_ramp() {
        let v: Vec<f64> = (1..=1000).map(f64::from).collect();
        let p = latency_percentiles(&v).unwrap();
        assert!((p[0] - 500.0).abs() < 2.0, "{p:?}");
        assert!((p[1] - 950.0).abs() < 2.0);
        assert!((p[2] - 990.0).abs() < 2.0);
        assert!((p[3] - 999.0).abs() < 2.0);
        assert!(latency_percentiles(&[]).is_none());
    }

    #[test]
    fn metrics_cover_all_sources_and_respect_filter() {
        let run = RunData {
            wall_secs: 2.0,
            sample_hz: 100.0,
            cpu: Some(Folded::parse("m;a 50\nm;b 50\n").unwrap()),
            alloc_count: Some(Folded::parse("m;a 7\n").unwrap()),
            latencies_ms: Some(vec![1.0, 2.0, 3.0]),
            ..RunData::default()
        };
        let all = run.metrics(&Filter::default());
        assert_eq!(all.values[&MetricId::new(MetricKind::CpuSelf, "a")], 0.5);
        assert_eq!(
            all.values[&MetricId::new(MetricKind::CpuInclusive, "m")],
            1.0
        );
        assert_eq!(all.values[&MetricId::new(MetricKind::AllocCount, "a")], 7.0);
        assert!(
            all.values
                .contains_key(&MetricId::new(MetricKind::LatencyP99, OPERATIONS))
        );
        let f = Filter {
            include: vec![],
            exclude: vec!["b".into()],
        };
        assert!(!f.allows("b"));
        let only_a = run.metrics(&f);
        assert!(
            !only_a
                .values
                .contains_key(&MetricId::new(MetricKind::CpuSelf, "b"))
        );
    }
}
