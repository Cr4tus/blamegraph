//! Decides which metrics genuinely changed between a base and a head group of runs.
//!
//! The procedure is documented in `docs/statistics.md`:
//!
//! 1. For every metric id, compare the per-run observations of the two groups.
//! 2. Keep candidates whose Hodges-Lehmann shift passes the practical thresholds.
//! 3. Test candidates with a two-sided Mann-Whitney U test and adjust with
//!    Benjamini-Hochberg.
//! 4. Confirm a change only if `q <= fdr` and the bootstrap interval excludes zero.
//! 5. Report "inconclusive" when there are too few runs or wall time is too noisy and
//!    nothing was confirmed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::model::{Family, MetricId, MetricKind, RunMetrics};
use crate::stats::{self, PValueMethod};

/// Overall result of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// No confirmed regression and the data were good enough to say so.
    Pass,
    /// At least one metric got confirmably worse.
    Regression,
    /// Too few runs or too much noise to decide.
    Inconclusive,
}

impl Status {
    /// Stable process exit code: 0 pass, 1 regression, 4 inconclusive.
    pub fn exit_code(self) -> i32 {
        match self {
            Self::Pass => 0,
            Self::Regression => 1,
            Self::Inconclusive => 4,
        }
    }
}

/// What the test concluded for one metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Significantly larger in head (worse).
    Regressed,
    /// Significantly smaller in head (better).
    Improved,
    /// Passed the practical threshold but not the statistical one: treated as noise.
    Fluctuation,
}

/// Whether an inclusive-time change comes from the function itself or from its callees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Driver {
    /// At least half of the inclusive shift is the function's own self time.
    SelfDriven,
    /// Most of the shift is in functions it calls.
    CalleeDriven,
}

/// Comparison of one metric between the two groups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Metric kind.
    pub kind: MetricKind,
    /// Function or pseudo-name.
    pub name: String,
    /// Median of the base runs.
    pub base_median: f64,
    /// Median of the head runs.
    pub head_median: f64,
    /// Hodges-Lehmann shift, head minus base.
    pub shift: f64,
    /// `|shift| / base_median`; `None` when the base median is zero.
    pub rel_change: Option<f64>,
    /// Lower end of the bootstrap interval of the shift (only for significant results).
    pub ci_low: Option<f64>,
    /// Upper end of the bootstrap interval of the shift.
    pub ci_high: Option<f64>,
    /// Raw two-sided Mann-Whitney p-value.
    pub p: f64,
    /// Benjamini-Hochberg adjusted p-value.
    pub q: f64,
    /// How the p-value was computed.
    pub method: PValueMethod,
    /// Conclusion.
    pub outcome: Outcome,
    /// Self or callee driven, for inclusive CPU time.
    pub driver: Option<Driver>,
}

/// A regressed function ranked by how much of the total shift it explains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Culprit {
    /// Function name.
    pub name: String,
    /// Which metric regressed.
    pub kind: MetricKind,
    /// Shift in the metric's unit.
    pub shift: f64,
    /// Share of the summed positive shifts of the same metric kind, in `[0, 1]`.
    pub share: f64,
    /// Base median.
    pub base_median: f64,
    /// Head median.
    pub head_median: f64,
    /// Changed files that probably contain the cause (filled by [`crate::changes`]).
    pub files: Vec<String>,
    /// Library functions through which the cost reached this function (filled by
    /// [`crate::attribute`]). When set, `base_median` and `head_median` include the time spent
    /// in those callees.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<String>,
}

/// Assessment of whether the data can support a decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Noise {
    /// Runs in the base group.
    pub runs_base: usize,
    /// Runs in the head group.
    pub runs_head: usize,
    /// Required minimum runs per group.
    pub min_runs: usize,
    /// Wall-time coefficient of variation of the base group.
    pub cv_base: f64,
    /// Wall-time coefficient of variation of the head group.
    pub cv_head: f64,
    /// Allowed coefficient of variation.
    pub max_cv: f64,
    /// Whether there are fewer runs than required.
    pub too_few_runs: bool,
    /// Whether wall time varies more than allowed.
    pub noisy: bool,
}

/// The complete result of a comparison.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    /// Overall status.
    pub status: Status,
    /// Seed used for all random choices.
    pub seed: u64,
    /// False discovery rate used.
    pub fdr: f64,
    /// Bootstrap confidence level used.
    pub confidence: f64,
    /// Number of metric ids examined.
    pub examined: usize,
    /// Number of metric ids that passed the practical threshold and were tested.
    pub tested: usize,
    /// Tested metrics, most significant first. Metrics below the threshold are not listed.
    pub findings: Vec<Finding>,
    /// Regressed functions, largest contribution first.
    pub culprits: Vec<Culprit>,
    /// Noise assessment.
    pub noise: Noise,
    /// One-sentence explanation of the status.
    pub summary: String,
    /// Whether the deterministic effect-size rule was used instead of the rank test.
    #[serde(default)]
    pub deterministic: bool,
    /// Problems with the data that the reader should know about, for example unusable stacks.
    #[serde(default)]
    pub warnings: Vec<String>,
    /// Call-stack quality of the CPU samples, when it was checked.
    #[serde(default)]
    pub stack_quality: Option<crate::stacks::StackQuality>,
    /// Limits of this result that the reader should know about, for example a metric that
    /// could not be measured for this program.
    #[serde(default)]
    pub notes: Vec<String>,
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn min_max(v: &[f64]) -> (f64, f64) {
    v.iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &x| {
            (lo.min(x), hi.max(x))
        })
}

/// Every head value is above every base value.
fn separated_up(x: &[f64], y: &[f64]) -> bool {
    min_max(y).0 > min_max(x).1
}

/// Every head value is below every base value.
fn separated_down(x: &[f64], y: &[f64]) -> bool {
    min_max(y).1 < min_max(x).0
}

fn column(runs: &[RunMetrics], id: &MetricId) -> Vec<f64> {
    runs.iter()
        .map(|r| r.values.get(id).copied().unwrap_or(0.0))
        .collect()
}

/// Compares the runs of a base and a head version.
///
/// Absent metrics count as zero in a run. The result depends only on the inputs and
/// `cfg.stats.seed`.
///
/// ```
/// use blamegraph_core::analyze::{analyze, Status};
/// use blamegraph_core::config::{Config, Filter};
/// use blamegraph_core::testing::{rng, synthetic_run};
///
/// let mut r = rng(1);
/// let mut group = |hot: f64| -> Vec<_> {
///     (0..10)
///         .map(|_| {
///             synthetic_run(&mut r, &[("main;hot", hot), ("main;io", 1.0)], 1000.0, 0.02, 0.0)
///                 .metrics(&Filter::default())
///         })
///         .collect()
/// };
/// let (base, head) = (group(2.0), group(3.0));
/// let verdict = analyze(&base, &head, &Config::default());
/// assert_eq!(verdict.status, Status::Regression);
/// assert_eq!(verdict.culprits[0].name, "hot");
/// ```
pub fn analyze(base: &[RunMetrics], head: &[RunMetrics], cfg: &Config) -> Verdict {
    let sc = &cfg.stats;
    let ids: BTreeSet<&MetricId> = base
        .iter()
        .chain(head)
        .flat_map(|r| r.values.keys())
        .collect();

    struct Cand {
        id: MetricId,
        x: Vec<f64>,
        y: Vec<f64>,
        shift: f64,
        base_med: f64,
        head_med: f64,
        rel: Option<f64>,
        mw: stats::MannWhitney,
        det: bool,
    }
    let deterministic = cfg.deterministic_only();
    let mut cands: Vec<Cand> = Vec::new();
    // Positive shift per kind among candidates: denominator of the contribution share.
    let mut positive_total: BTreeMap<MetricKind, f64> = BTreeMap::new();
    let examined = ids.len();
    for id in ids {
        // Wall time is not measured under callgrind, so it says nothing there.
        if deterministic && id.kind == MetricKind::Wall {
            continue;
        }
        let x = column(base, id);
        let y = column(head, id);
        let shift = stats::hodges_lehmann(&x, &y);
        if !shift.is_finite() || shift == 0.0 {
            continue;
        }
        let th = cfg.thresholds.get(id.kind.family());
        let base_med = stats::median(&x);
        let rel = (base_med != 0.0).then(|| shift.abs() / base_med.abs());
        if shift.abs() < th.min_abs || rel.is_some_and(|r| r < th.min_rel) {
            continue;
        }
        let det = deterministic && id.kind.family() == Family::Instructions;
        // Jitter in the environment (address layout, environment size) moves counts a little.
        if det && rel.is_some_and(|r| r < sc.noise_floor) {
            continue;
        }
        if shift > 0.0 {
            *positive_total.entry(id.kind).or_insert(0.0) += shift;
        }
        let mut mw = stats::mann_whitney(&x, &y);
        if det && (separated_up(&x, &y) || separated_down(&x, &y)) {
            mw.p = stats::exact_separation_p(x.len(), y.len());
        }
        cands.push(Cand {
            id: id.clone(),
            head_med: stats::median(&y),
            x,
            y,
            shift,
            base_med,
            rel,
            mw,
            det,
        });
    }

    let q = stats::benjamini_hochberg(&cands.iter().map(|c| c.mw.p).collect::<Vec<_>>());
    // Deterministic metrics skip the rank test: with near-zero variance it has no power at
    // small run counts and is degenerate on ties. Clear separation of the two groups plus a
    // relative effect above the threshold and the noise floor decides instead.
    let q: Vec<f64> = cands
        .iter()
        .zip(q)
        .map(|(c, q)| if c.det { c.mw.p } else { q })
        .collect();
    let tested = cands.len();
    let mut findings: Vec<Finding> = Vec::with_capacity(tested);
    for (c, q) in cands.into_iter().zip(q) {
        let significant = q <= sc.fdr;
        let (mut ci_low, mut ci_high, mut outcome) = (None, None, Outcome::Fluctuation);
        if c.det {
            let up = c.shift > 0.0 && separated_up(&c.x, &c.y);
            let down = c.shift < 0.0 && separated_down(&c.x, &c.y);
            // Exact range of all pairwise head-minus-base differences.
            let (xmin, xmax) = min_max(&c.x);
            let (ymin, ymax) = min_max(&c.y);
            ci_low = Some(ymin - xmax);
            ci_high = Some(ymax - xmin);
            if up {
                outcome = Outcome::Regressed;
            } else if down {
                outcome = Outcome::Improved;
            }
        } else if significant {
            let seed = sc.seed ^ fnv1a(&format!("{:?}/{}", c.id.kind, c.id.name));
            let (lo, hi) = stats::bootstrap_shift_ci(&c.x, &c.y, sc.bootstrap, sc.confidence, seed);
            ci_low = Some(lo);
            ci_high = Some(hi);
            if c.shift > 0.0 && lo > 0.0 {
                outcome = Outcome::Regressed;
            } else if c.shift < 0.0 && hi < 0.0 {
                outcome = Outcome::Improved;
            }
        }
        findings.push(Finding {
            kind: c.id.kind,
            name: c.id.name,
            base_median: c.base_med,
            head_median: c.head_med,
            shift: c.shift,
            rel_change: c.rel,
            ci_low,
            ci_high,
            p: c.mw.p,
            q,
            method: c.mw.method,
            outcome,
            driver: None,
        });
    }
    findings.sort_by(|a, b| {
        a.q.total_cmp(&b.q)
            .then(b.shift.abs().total_cmp(&a.shift.abs()))
    });

    // Self-driven versus callee-driven inclusive CPU changes.
    let self_shift: BTreeMap<&str, f64> = findings
        .iter()
        .filter(|f| f.kind == MetricKind::CpuSelf && f.outcome == Outcome::Regressed)
        .map(|f| (f.name.as_str(), f.shift))
        .collect();
    let drivers: Vec<Option<Driver>> = findings
        .iter()
        .map(|f| {
            (f.kind == MetricKind::CpuInclusive && f.outcome == Outcome::Regressed).then(|| {
                let s = self_shift.get(f.name.as_str()).copied().unwrap_or(0.0);
                if s >= 0.5 * f.shift {
                    Driver::SelfDriven
                } else {
                    Driver::CalleeDriven
                }
            })
        })
        .collect();
    for (f, d) in findings.iter_mut().zip(drivers) {
        f.driver = d;
    }

    let mut culprits: Vec<Culprit> = findings
        .iter()
        .filter(|f| f.outcome == Outcome::Regressed && f.kind.is_function_self())
        .map(|f| Culprit {
            name: f.name.clone(),
            kind: f.kind,
            shift: f.shift,
            share: f.shift / positive_total.get(&f.kind).copied().unwrap_or(f.shift),
            base_median: f.base_median,
            head_median: f.head_median,
            files: Vec::new(),
            via: Vec::new(),
        })
        .collect();
    culprits.sort_by(|a, b| {
        b.share
            .total_cmp(&a.share)
            .then_with(|| a.name.cmp(&b.name))
    });

    // Noise assessment on wall time.
    let wall = MetricId::new(MetricKind::Wall, crate::model::PROCESS);
    let cv_base = stats::coefficient_of_variation(&column(base, &wall));
    let cv_head = stats::coefficient_of_variation(&column(head, &wall));
    let min_runs = if deterministic {
        sc.min_runs_deterministic
    } else {
        sc.min_runs
    };
    let noise = Noise {
        runs_base: base.len(),
        runs_head: head.len(),
        min_runs,
        cv_base,
        cv_head,
        max_cv: sc.max_cv,
        too_few_runs: base.len() < min_runs || head.len() < min_runs,
        noisy: !deterministic && (cv_base > sc.max_cv || cv_head > sc.max_cv),
    };

    let regressed = findings.iter().any(|f| f.outcome == Outcome::Regressed);
    let (status, summary) = if noise.too_few_runs {
        (
            Status::Inconclusive,
            format!(
                "Inconclusive: {} base and {} head runs, at least {} per side are needed.",
                noise.runs_base, noise.runs_head, noise.min_runs
            ),
        )
    } else if regressed {
        let n = findings
            .iter()
            .filter(|f| f.outcome == Outcome::Regressed)
            .count();
        (
            Status::Regression,
            format!("Regression: {n} metric(s) got significantly worse."),
        )
    } else if noise.noisy {
        (
            Status::Inconclusive,
            format!(
                "Inconclusive: wall-time variation (CV {:.0}% base, {:.0}% head) exceeds the \
                 allowed {:.0}% and no regression could be confirmed. Use more runs or a quieter \
                 machine.",
                cv_base * 100.0,
                cv_head * 100.0,
                sc.max_cv * 100.0
            ),
        )
    } else {
        (
            Status::Pass,
            "Pass: no metric got significantly worse.".to_owned(),
        )
    };

    Verdict {
        status,
        seed: sc.seed,
        fdr: sc.fdr,
        confidence: sc.confidence,
        examined,
        tested,
        findings,
        culprits,
        noise,
        summary,
        deterministic,
        warnings: Vec::new(),
        stack_quality: None,
        notes: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Filter;
    use crate::testing::{rng, synthetic_run};

    fn runs(seed: u64, n: usize, stacks: &[(&str, f64)], cv: f64, drift: f64) -> Vec<RunMetrics> {
        let mut r = rng(seed);
        (0..n)
            .map(|_| synthetic_run(&mut r, stacks, 1000.0, cv, drift).metrics(&Filter::default()))
            .collect()
    }

    const BASE: [(&str, f64); 4] = [
        ("main;parse", 1.0),
        ("main;hot_loop", 2.0),
        ("main;hot_loop;checksum", 1.0),
        ("main;io", 0.5),
    ];

    #[test]
    fn identical_runs_pass() {
        let a = runs(1, 10, &BASE, 0.0, 0.0);
        let v = analyze(&a, &a, &Config::default());
        assert_eq!(v.status, Status::Pass);
        assert!(v.findings.is_empty());
        assert_eq!(v.status.exit_code(), 0);
    }

    #[test]
    fn injected_regression_names_the_culprit() {
        let head_stacks = [
            ("main;parse", 1.0),
            ("main;hot_loop", 2.6),
            ("main;hot_loop;checksum", 1.0),
            ("main;io", 0.5),
        ];
        let a = runs(1, 10, &BASE, 0.03, 0.02);
        let b = runs(2, 10, &head_stacks, 0.03, 0.02);
        let v = analyze(&a, &b, &Config::default());
        assert_eq!(v.status, Status::Regression, "{:#?}", v.findings);
        assert_eq!(v.culprits[0].name, "hot_loop");
        assert_eq!(v.culprits[0].kind, MetricKind::CpuSelf);
        assert!(v.culprits[0].share > 0.9);
        // main's inclusive time grew only because of hot_loop.
        let main_incl = v
            .findings
            .iter()
            .find(|f| f.kind == MetricKind::CpuInclusive && f.name == "main")
            .unwrap();
        assert_eq!(main_incl.driver, Some(Driver::CalleeDriven));
        let hot_incl = v
            .findings
            .iter()
            .find(|f| f.kind == MetricKind::CpuInclusive && f.name == "hot_loop")
            .unwrap();
        assert_eq!(hot_incl.driver, Some(Driver::SelfDriven));
    }

    #[test]
    fn improvement_is_not_a_regression() {
        let faster = [
            ("main;parse", 1.0),
            ("main;hot_loop", 1.0),
            ("main;io", 0.5),
        ];
        let v = analyze(
            &runs(1, 10, &BASE, 0.02, 0.0),
            &runs(2, 10, &faster, 0.02, 0.0),
            &Config::default(),
        );
        assert_eq!(v.status, Status::Pass);
        assert!(v.findings.iter().any(|f| f.outcome == Outcome::Improved));
    }

    #[test]
    fn small_shift_below_threshold_is_ignored() {
        let slightly = [
            ("main;parse", 1.0),
            ("main;hot_loop", 2.05),
            ("main;io", 0.5),
        ];
        let v = analyze(
            &runs(1, 10, &BASE, 0.005, 0.0),
            &runs(2, 10, &slightly, 0.005, 0.0),
            &Config::default(),
        );
        assert!(
            v.findings
                .iter()
                .all(|f| f.name != "hot_loop" || f.kind != MetricKind::CpuSelf)
        );
        assert_eq!(v.status, Status::Pass);
    }

    #[test]
    fn too_few_runs_is_inconclusive() {
        let head = [
            ("main;parse", 1.0),
            ("main;hot_loop", 3.0),
            ("main;io", 0.5),
        ];
        let v = analyze(
            &runs(1, 3, &BASE, 0.01, 0.0),
            &runs(2, 3, &head, 0.01, 0.0),
            &Config::default(),
        );
        assert_eq!(v.status, Status::Inconclusive);
        assert_eq!(v.status.exit_code(), 4);
        assert!(v.noise.too_few_runs);
    }

    #[test]
    fn heavy_noise_without_confirmed_change_is_inconclusive() {
        let v = analyze(
            &runs(1, 10, &BASE, 0.0, 0.8),
            &runs(2, 10, &BASE, 0.0, 0.8),
            &Config::default(),
        );
        assert!(v.noise.noisy);
        assert_eq!(v.status, Status::Inconclusive);
        assert!(v.summary.contains("Inconclusive"));
    }

    #[test]
    fn analysis_is_deterministic() {
        let head = [
            ("main;parse", 1.0),
            ("main;hot_loop", 2.8),
            ("main;io", 0.5),
        ];
        let (a, b) = (runs(1, 8, &BASE, 0.03, 0.02), runs(2, 8, &head, 0.03, 0.02));
        assert_eq!(
            analyze(&a, &b, &Config::default()),
            analyze(&a, &b, &Config::default())
        );
    }

    #[test]
    fn function_new_in_head_counts_as_regression() {
        let head = [
            ("main;parse", 1.0),
            ("main;hot_loop", 2.0),
            ("main;io", 0.5),
            ("main;surprise", 1.0),
        ];
        let v = analyze(
            &runs(1, 10, &BASE, 0.02, 0.0),
            &runs(2, 10, &head, 0.02, 0.0),
            &Config::default(),
        );
        assert_eq!(v.status, Status::Regression);
        assert_eq!(v.culprits[0].name, "surprise");
        assert_eq!(
            v.findings
                .iter()
                .find(|f| f.name == "surprise")
                .unwrap()
                .rel_change,
            None
        );
    }
}
