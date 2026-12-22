//! Configuration (`blamegraph.toml`), with defaults and validation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::model::Family;

/// Practical-significance threshold: a change must exceed both to count.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Threshold {
    /// Minimum relative change, e.g. `0.10` for 10 percent.
    pub min_rel: f64,
    /// Minimum absolute change in the metric's unit.
    pub min_abs: f64,
}

/// Thresholds per metric family.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Thresholds {
    /// Whole-process wall time, seconds.
    pub wall: Threshold,
    /// CPU time per function, seconds.
    pub cpu: Threshold,
    /// Allocated bytes per function.
    pub alloc_bytes: Threshold,
    /// Allocation count per function.
    pub alloc_count: Threshold,
    /// Futex calls per function.
    pub lock: Threshold,
    /// Latency percentiles, milliseconds.
    pub latency: Threshold,
    /// Instructions retired per function.
    pub instructions: Threshold,
}

impl Default for Thresholds {
    fn default() -> Self {
        let t = |min_rel, min_abs| Threshold { min_rel, min_abs };
        Self {
            wall: t(0.05, 0.010),
            cpu: t(0.10, 0.010),
            alloc_bytes: t(0.10, 4096.0),
            alloc_count: t(0.10, 100.0),
            lock: t(0.20, 50.0),
            latency: t(0.10, 0.1),
            instructions: t(0.01, 100_000.0),
        }
    }
}

impl Thresholds {
    /// Threshold for a metric family.
    pub fn get(&self, f: Family) -> Threshold {
        match f {
            Family::Wall => self.wall,
            Family::Cpu => self.cpu,
            Family::AllocBytes => self.alloc_bytes,
            Family::AllocCount => self.alloc_count,
            Family::Lock => self.lock,
            Family::Latency => self.latency,
            Family::Instructions => self.instructions,
        }
    }
}

/// Which functions take part in the comparison. Patterns use `*` as a wildcard.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Filter {
    /// If non-empty, only functions matching one of these are compared.
    pub include: Vec<String>,
    /// Functions matching one of these are never compared.
    pub exclude: Vec<String>,
}

impl Filter {
    /// Whether a function passes the include and exclude patterns.
    pub fn allows(&self, function: &str) -> bool {
        (self.include.is_empty() || self.include.iter().any(|p| glob_match(p, function)))
            && !self.exclude.iter().any(|p| glob_match(p, function))
    }
}

/// Matches `text` against a pattern where `*` matches any run of characters.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Statistical settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StatsConfig {
    /// False discovery rate for Benjamini-Hochberg.
    pub fdr: f64,
    /// Confidence level of the bootstrap interval.
    pub confidence: f64,
    /// Number of bootstrap resamples.
    pub bootstrap: usize,
    /// Fewer runs per side than this is inconclusive.
    pub min_runs: usize,
    /// Wall-time coefficient of variation above this is noisy.
    pub max_cv: f64,
    /// Seed for every random choice.
    pub seed: u64,
    /// Deterministic metrics: relative differences below this are environment jitter (ASLR,
    /// environment size) and never count as a change.
    pub noise_floor: f64,
    /// Fewer runs per side than this is inconclusive when only deterministic metrics are
    /// collected.
    pub min_runs_deterministic: usize,
}

impl Default for StatsConfig {
    fn default() -> Self {
        Self {
            fdr: 0.05,
            confidence: 0.95,
            bootstrap: 2000,
            min_runs: 5,
            max_cv: 0.30,
            seed: 1,
            noise_floor: 0.002,
            min_runs_deterministic: 3,
        }
    }
}

/// Settings for collecting runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RunConfig {
    /// Runs per version.
    pub runs: usize,
    /// Unrecorded warm-up runs per version.
    pub warmup: usize,
    /// `perf` sampling frequency in Hz.
    pub sample_hz: u32,
    /// Metrics to collect: `cpu`, `alloc`, `lock`, `latency`.
    pub metrics: Vec<String>,
    /// Whether `perf script` should demangle symbols.
    pub demangle: bool,
    /// `perf record` call-graph mode: `fp`, `dwarf`, `lbr` or `auto`.
    pub call_graph: String,
    /// Bytes of stack copied per sample in `dwarf` mode (multiple of 8, at most 65528).
    pub dwarf_stack_bytes: u32,
    /// Source of the `instructions` metric: `perf` (hardware counter), `callgrind`
    /// (valgrind, deterministic, 20 to 50 times slower) or `auto` (perf if the machine has
    /// the counter, callgrind otherwise).
    pub instructions_source: String,
    /// How often to time the whole command when the `latency` metric is on and the program
    /// writes no latency file itself.
    pub latency_iterations: usize,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            runs: 10,
            warmup: 1,
            sample_hz: 999,
            metrics: vec!["cpu".into()],
            demangle: true,
            call_graph: "fp".into(),
            dwarf_stack_bytes: 8192,
            instructions_source: "auto".into(),
            latency_iterations: 20,
        }
    }
}

impl RunConfig {
    /// Whether a metric source is enabled.
    pub fn wants(&self, metric: &str) -> bool {
        self.metrics.iter().any(|m| m == metric)
    }

    /// Whether only callgrind instruction counts are collected (see
    /// [`Config::deterministic_only`]).
    pub fn deterministic_only(&self) -> bool {
        self.metrics == ["instructions"] && self.instructions_source == "callgrind"
    }
}

/// What to do about samples whose call stacks are unusable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct QualityConfig {
    /// `inconclusive` turns a passing verdict into an inconclusive one when the stacks are
    /// poor, `warn` only reports it, `off` skips the check.
    pub action: String,
    /// Share of unusable samples above which a warning is printed.
    pub warn_bad_share: f64,
    /// Share of unusable samples above which the stacks count as poor.
    pub max_bad_share: f64,
    /// Fewer CPU samples than this per group are too few to judge.
    pub min_samples: u64,
}

impl Default for QualityConfig {
    fn default() -> Self {
        Self {
            action: "inconclusive".into(),
            warn_bad_share: 0.2,
            max_bad_share: 0.5,
            min_samples: 50,
        }
    }
}

/// Baseline mode: compare against a stored result directory instead of running base.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BaselineConfig {
    /// Directory produced by an earlier `blamegraph run`.
    pub path: Option<String>,
}

/// How to build and start the program when `gate` compares two git refs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BuildConfig {
    /// Shell command that builds the program, run inside each ref's checkout.
    pub command: Option<String>,
    /// Built executable, relative to `workdir` (or absolute).
    pub bin: Option<String>,
    /// Arguments passed to the executable.
    pub args: Vec<String>,
    /// Extra environment variables for the build and for the profiled program.
    pub env: BTreeMap<String, String>,
    /// Directory inside the repository where the build runs and the program starts.
    pub workdir: Option<String>,
    /// Build time limit in seconds.
    pub timeout_secs: u64,
    /// Directory that keeps built binaries between runs, and is offered to build recipes as
    /// `BLAMEGRAPH_CACHE_DIR`.
    pub cache_dir: Option<String>,
    /// Base revision to build.
    pub base_ref: Option<String>,
    /// Head revision to build.
    pub head_ref: Option<String>,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            command: None,
            bin: None,
            args: Vec::new(),
            env: BTreeMap::new(),
            workdir: None,
            timeout_secs: 1800,
            cache_dir: None,
            base_ref: None,
            head_ref: None,
        }
    }
}

impl BuildConfig {
    /// Checks the settings that do not depend on the command line.
    ///
    /// # Errors
    /// Returns [`Error::Config`] naming the offending key.
    pub fn validate(&self) -> Result<(), Error> {
        let bad = |m: String| Err(Error::Config(m));
        for (key, v) in [
            ("command", &self.command),
            ("bin", &self.bin),
            ("base_ref", &self.base_ref),
            ("head_ref", &self.head_ref),
            ("cache_dir", &self.cache_dir),
        ] {
            if v.as_deref().is_some_and(|s| s.trim().is_empty()) {
                return bad(format!("build.{key} must not be empty"));
            }
        }
        if self.timeout_secs == 0 {
            return bad("build.timeout_secs must be at least 1".into());
        }
        if let Some(w) = &self.workdir {
            let p = std::path::Path::new(w);
            if p.is_absolute()
                || p.components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return bad(
                    "build.workdir must be a relative path inside the repository (no `..`)".into(),
                );
            }
        }
        for k in self.env.keys() {
            if k.is_empty() || k.contains('=') || k.contains('\0') {
                return bad(format!("build.env has an invalid variable name `{k}`"));
            }
        }
        Ok(())
    }
}

/// The whole configuration file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Run collection.
    pub run: RunConfig,
    /// Statistics.
    pub stats: StatsConfig,
    /// Practical thresholds.
    pub thresholds: Thresholds,
    /// Function filter.
    pub filter: Filter,
    /// Baseline mode.
    pub baseline: BaselineConfig,
    /// Building two git refs.
    pub build: BuildConfig,
    /// Call-stack quality check.
    pub quality: QualityConfig,
}

const KNOWN_METRICS: [&str; 5] = ["cpu", "alloc", "lock", "latency", "instructions"];

impl Config {
    /// Parses and validates a TOML document.
    ///
    /// # Errors
    /// Returns [`Error::Config`] for syntax errors, unknown keys or out-of-range values.
    pub fn from_toml(text: &str) -> Result<Self, Error> {
        let c: Config = toml::from_str(text).map_err(|e| Error::Config(e.to_string()))?;
        c.validate()?;
        Ok(c)
    }

    /// Checks value ranges.
    ///
    /// # Errors
    /// Returns [`Error::Config`] describing the first invalid value.
    pub fn validate(&self) -> Result<(), Error> {
        let bad = |m: &str| Err(Error::Config(m.to_owned()));
        if !(self.stats.fdr > 0.0 && self.stats.fdr < 1.0) {
            return bad("stats.fdr must be between 0 and 1 (exclusive)");
        }
        if !(self.stats.confidence > 0.0 && self.stats.confidence < 1.0) {
            return bad("stats.confidence must be between 0 and 1 (exclusive)");
        }
        if self.stats.min_runs < 3 {
            return bad("stats.min_runs must be at least 3");
        }
        if self.run.runs == 0 {
            return bad("run.runs must be at least 1");
        }
        if self.run.sample_hz == 0 {
            return bad("run.sample_hz must be positive");
        }
        if !["fp", "dwarf", "lbr", "auto"].contains(&self.run.call_graph.as_str()) {
            return bad("run.call_graph must be fp, dwarf, lbr or auto");
        }
        let d = self.run.dwarf_stack_bytes;
        if d == 0 || d & 7 != 0 || d > 65528 {
            return bad("run.dwarf_stack_bytes must be a multiple of 8 between 8 and 65528");
        }
        if !["auto", "perf", "callgrind"].contains(&self.run.instructions_source.as_str()) {
            return bad("run.instructions_source must be auto, perf or callgrind");
        }
        if !["inconclusive", "warn", "off"].contains(&self.quality.action.as_str()) {
            return bad("quality.action must be inconclusive, warn or off");
        }
        let q = &self.quality;
        if !(0.0..=1.0).contains(&q.warn_bad_share)
            || !(0.0..=1.0).contains(&q.max_bad_share)
            || q.warn_bad_share > q.max_bad_share
        {
            return bad(
                "quality.warn_bad_share and quality.max_bad_share must be in [0, 1] with warn <= max",
            );
        }
        if !(0.0..1.0).contains(&self.stats.noise_floor) {
            return bad("stats.noise_floor must be in [0, 1)");
        }
        if self.stats.min_runs_deterministic < 2 {
            return bad("stats.min_runs_deterministic must be at least 2");
        }
        if self.run.latency_iterations == 0 {
            return bad("run.latency_iterations must be at least 1");
        }
        self.build.validate()?;
        if self.stats.max_cv <= 0.0 {
            return bad("stats.max_cv must be positive");
        }
        if let Some(m) = self
            .run
            .metrics
            .iter()
            .find(|m| !KNOWN_METRICS.contains(&m.as_str()))
        {
            return Err(Error::Config(format!(
                "unknown metric `{m}`; expected one of {}",
                KNOWN_METRICS.join(", ")
            )));
        }
        for t in [
            self.thresholds.wall,
            self.thresholds.cpu,
            self.thresholds.alloc_bytes,
            self.thresholds.alloc_count,
            self.thresholds.lock,
            self.thresholds.latency,
            self.thresholds.instructions,
        ] {
            if t.min_rel < 0.0 || t.min_abs < 0.0 {
                return bad("thresholds must not be negative");
            }
        }
        Ok(())
    }

    /// Whether every collected metric is deterministic (instruction counts from callgrind), so
    /// that run-to-run variance is near zero and the rank test does not apply. Wall time is
    /// ignored in that case because it is not measured under callgrind.
    pub fn deterministic_only(&self) -> bool {
        self.run.deterministic_only()
    }

    /// Whether a metric source (`cpu`, `alloc`, `lock`, `latency`) is enabled.
    pub fn wants(&self, metric: &str) -> bool {
        self.run.metrics.iter().any(|m| m == metric)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        Config::default().validate().unwrap();
        assert_eq!(Config::from_toml("").unwrap(), Config::default());
    }

    #[test]
    fn parses_overrides() {
        let c = Config::from_toml(
            "[run]\nruns = 20\nmetrics = [\"cpu\", \"alloc\"]\n[stats]\nfdr = 0.01\n\
             [thresholds.cpu]\nmin_rel = 0.2\nmin_abs = 0.5\n[filter]\nexclude = [\"std::*\"]\n\
             [baseline]\npath = \"base\"\n",
        )
        .unwrap();
        assert_eq!(c.run.runs, 20);
        assert_eq!(c.stats.fdr, 0.01);
        assert_eq!(c.thresholds.cpu.min_abs, 0.5);
        assert!(c.wants("alloc") && !c.wants("lock"));
        assert_eq!(c.baseline.path.as_deref(), Some("base"));
    }

    #[test]
    fn rejects_bad_input() {
        for bad in [
            "[stats]\nfdr = 2.0\n",
            "[stats]\nmin_runs = 1\n",
            "[run]\nruns = 0\n",
            "[run]\nmetrics = [\"gpu\"]\n",
            "unknown = 1\n",
            "[thresholds.cpu]\nmin_rel = -1\nmin_abs = 0\n",
            "[run\n",
            "[run]\ncall_graph = \"magic\"\n",
            "[run]\nlatency_iterations = 0\n",
            "[build]\ncommand = \"  \"\n",
            "[build]\ntimeout_secs = 0\n",
            "[build]\nworkdir = \"/abs\"\n",
            "[build]\nworkdir = \"../up\"\n",
            "[build.env]\n\"A=B\" = \"x\"\n",
            "[build]\nbogus = 1\n",
            "[build]\nargs = \"not a list\"\n",
            "[run]\ndwarf_stack_bytes = 12\n",
            "[run]\ninstructions_source = \"x\"\n",
            "[quality]\naction = \"x\"\n",
            "[quality]\nwarn_bad_share = 0.9\nmax_bad_share = 0.5\n",
            "[stats]\nnoise_floor = 1.5\n",
        ] {
            assert!(
                matches!(Config::from_toml(bad), Err(Error::Config(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn parses_build_section() {
        let c = Config::from_toml(
            "[build]\ncommand = \"make\"\nbin = \"out/app\"\nargs = [\"-n\", \"5\"]\n\
             workdir = \"svc\"\ntimeout_secs = 60\n[build.env]\nCC = \"gcc\"\n",
        )
        .unwrap();
        assert_eq!(c.build.command.as_deref(), Some("make"));
        assert_eq!(c.build.args, ["-n", "5"]);
        assert_eq!(c.build.env["CC"], "gcc");
        assert_eq!(c.build.timeout_secs, 60);
        assert_eq!(Config::default().build.timeout_secs, 1800);
    }

    #[test]
    fn glob_matching() {
        assert!(glob_match("*", "anything"));
        assert!(glob_match("std::*", "std::vec::push"));
        assert!(!glob_match("std::*", "core::x"));
        assert!(glob_match("*hot*", "app::hot_loop"));
        assert!(glob_match("a*b*c", "aXXbYYc"));
        assert!(!glob_match("a*b*c", "aXXbYY"));
        assert!(glob_match("exact", "exact"));
        assert!(!glob_match("exact", "exactly"));
        assert!(glob_match("", ""));
    }

    #[test]
    fn filter_include_and_exclude() {
        let f = Filter {
            include: vec!["app::*".into()],
            exclude: vec!["app::skip*".into()],
        };
        assert!(f.allows("app::run"));
        assert!(!f.allows("app::skip_me"));
        assert!(!f.allows("other"));
        assert!(Filter::default().allows("anything"));
    }
}
