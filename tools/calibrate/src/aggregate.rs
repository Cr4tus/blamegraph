//! Aggregation of trials into rates with exact confidence intervals.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::binom::clopper_pearson;
use crate::model::{Kind, Probe, Trial, families_for, family_of};

/// Label of the summary over all runner types.
pub const POOLED: &str = "all runners (pooled)";

/// Confidence level of every interval in the report.
pub const CONFIDENCE: f64 = 0.95;

/// A proportion with its exact interval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    /// Trials counted.
    pub n: usize,
    /// Trials with the event.
    pub k: usize,
    /// `k / n`, or 0 when `n == 0`.
    pub rate: f64,
    /// Lower end of the 95 percent Clopper-Pearson interval.
    pub lo: f64,
    /// Upper end.
    pub hi: f64,
}

impl Rate {
    /// Builds a rate from counts.
    pub fn new(k: usize, n: usize) -> Self {
        let (lo, hi) = clopper_pearson(k, n, CONFIDENCE);
        Self {
            n,
            k,
            rate: if n == 0 { 0.0 } else { k as f64 / n as f64 },
            lo,
            hi,
        }
    }
}

/// Distribution of the wall-time coefficient of variation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CvStats {
    /// Trials counted.
    pub n: usize,
    /// Median.
    pub median: f64,
    /// 90th percentile.
    pub p90: f64,
    /// Maximum.
    pub max: f64,
}

/// Quantile with linear interpolation; `q` in `[0, 1]`. Empty input gives 0.
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    match sorted.len() {
        0 => 0.0,
        1 => sorted[0],
        n => {
            let pos = q.clamp(0.0, 1.0) * (n - 1) as f64;
            let lo = pos.floor() as usize;
            let hi = pos.ceil() as usize;
            sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
        }
    }
}

fn cv_stats(values: &[f64]) -> CvStats {
    let mut v: Vec<f64> = values.to_vec();
    v.sort_by(f64::total_cmp);
    CvStats {
        n: v.len(),
        median: quantile(&v, 0.5),
        p90: quantile(&v, 0.9),
        max: v.last().copied().unwrap_or(0.0),
    }
}

/// A/A results of one scenario and workload scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Scenario.
    pub scenario: String,
    /// Workload scale.
    pub scale: f64,
    /// Gate-level false positives (status `regression`).
    pub false_positive: Rate,
    /// Share of inconclusive results.
    pub inconclusive: Rate,
    /// Wall-time CV.
    pub cv: CvStats,
    /// Trials that failed to run (not counted above).
    pub errors: usize,
}

/// Detection power at one injected effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerPoint {
    /// Threshold set.
    pub config: String,
    /// Injected relative slowdown of `hot_loop`.
    pub effect: f64,
    /// Share of trials whose verdict names `hot_loop`.
    pub detected: Rate,
    /// Share of trials that were inconclusive.
    pub inconclusive: Rate,
}

/// Behaviour by UTC hour of day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HourBucket {
    /// UTC hour.
    pub hour: u32,
    /// A/A false positives in that hour.
    pub false_positive: Rate,
    /// Median CV in that hour.
    pub median_cv: f64,
}

/// Spread of noise between jobs, a proxy for noisy neighbours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobSpread {
    /// Jobs with A/A trials.
    pub jobs: usize,
    /// Lowest per-job median CV.
    pub min_median_cv: f64,
    /// Highest per-job median CV.
    pub max_median_cv: f64,
    /// Jobs whose A/A false-positive count was above zero.
    pub jobs_with_false_positive: usize,
}

/// Everything about one runner type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunnerSummary {
    /// Runner label.
    pub runner: String,
    /// Probes of the jobs that ran on it.
    pub probes: Vec<Probe>,
    /// Overall A/A false-positive rate at the default thresholds.
    pub false_positive: Rate,
    /// Overall A/A inconclusive rate.
    pub inconclusive: Rate,
    /// A/A false-positive rate with the sensitive (2 percent) thresholds, cpu scenarios only.
    pub sensitive_false_positive: Rate,
    /// Per metric family false-positive rate (a family counts when any of its metrics regressed).
    pub by_family: BTreeMap<String, Rate>,
    /// Per scenario and scale.
    pub cells: Vec<Cell>,
    /// Power sweep.
    pub power: Vec<PowerPoint>,
    /// By hour of day.
    pub hours: Vec<HourBucket>,
    /// Between-job noise spread.
    pub job_spread: JobSpread,
    /// Trials that did not run.
    pub errors: usize,
}

/// Whole report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// One entry per runner label.
    pub runners: Vec<RunnerSummary>,
    /// Total trials read.
    pub total_trials: usize,
}

fn is_fp(t: &Trial) -> bool {
    t.status == "regression"
}

fn is_aa_ok(t: &Trial) -> bool {
    t.kind == Kind::Aa && t.status != "error"
}

fn summarize(runner: &str, trials: &[&Trial], probes: &[&Probe]) -> RunnerSummary {
    // Default thresholds only: the false-positive claim is about production defaults.
    let aa: Vec<&Trial> = trials
        .iter()
        .copied()
        .filter(|t| t.kind == Kind::Aa && t.config == "default")
        .collect();
    let aa_ok: Vec<&Trial> = aa.iter().copied().filter(|t| is_aa_ok(t)).collect();
    let errors = trials.iter().filter(|t| t.status == "error").count();

    let count = |ts: &[&Trial], f: &dyn Fn(&Trial) -> bool| ts.iter().filter(|t| f(t)).count();
    let false_positive = Rate::new(count(&aa_ok, &is_fp), aa_ok.len());
    let inconclusive = Rate::new(count(&aa_ok, &|t| t.status == "inconclusive"), aa_ok.len());

    let sens: Vec<&Trial> = trials
        .iter()
        .copied()
        .filter(|t| is_aa_ok(t) && t.config == "sensitive")
        .collect();
    let sensitive_false_positive = Rate::new(count(&sens, &is_fp), sens.len());

    let mut by_family: BTreeMap<String, Rate> = BTreeMap::new();
    let mut fam_counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for t in &aa_ok {
        for fam in families_for(&t.metrics) {
            let e = fam_counts.entry(fam).or_default();
            e.1 += 1;
            if t.regressed_kinds.iter().any(|k| family_of(k) == fam) {
                e.0 += 1;
            }
        }
    }
    for (fam, (k, n)) in fam_counts {
        by_family.insert(fam.to_owned(), Rate::new(k, n));
    }

    let mut keys: Vec<(String, u64)> = aa
        .iter()
        .map(|t| (t.scenario.clone(), t.scale.to_bits()))
        .collect();
    keys.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(f64::from_bits(a.1).total_cmp(&f64::from_bits(b.1)))
    });
    keys.dedup();
    let cells = keys
        .into_iter()
        .map(|(scenario, bits)| {
            let scale = f64::from_bits(bits);
            let all: Vec<&Trial> = aa
                .iter()
                .copied()
                .filter(|t| t.scenario == scenario && t.scale.to_bits() == bits)
                .collect();
            let ok: Vec<&Trial> = all.iter().copied().filter(|t| is_aa_ok(t)).collect();
            let cvs: Vec<f64> = ok.iter().map(|t| t.cv()).collect();
            Cell {
                scenario,
                scale,
                false_positive: Rate::new(count(&ok, &is_fp), ok.len()),
                inconclusive: Rate::new(count(&ok, &|t| t.status == "inconclusive"), ok.len()),
                cv: cv_stats(&cvs),
                errors: all.len() - ok.len(),
            }
        })
        .collect();

    let mut pkeys: Vec<(String, u64)> = trials
        .iter()
        .filter(|t| t.kind == Kind::Power)
        .map(|t| (t.config.clone(), t.effect.to_bits()))
        .collect();
    pkeys.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(f64::from_bits(a.1).total_cmp(&f64::from_bits(b.1)))
    });
    pkeys.dedup();
    let power = pkeys
        .into_iter()
        .map(|(config, bits)| {
            let ok: Vec<&Trial> = trials
                .iter()
                .copied()
                .filter(|t| {
                    t.kind == Kind::Power
                        && t.status != "error"
                        && t.config == config
                        && t.effect.to_bits() == bits
                })
                .collect();
            PowerPoint {
                effect: f64::from_bits(bits),
                detected: Rate::new(
                    count(&ok, &|t| t.status == "regression" && t.hot_loop_found),
                    ok.len(),
                ),
                inconclusive: Rate::new(count(&ok, &|t| t.status == "inconclusive"), ok.len()),
                config,
            }
        })
        .collect();

    let mut hours = Vec::new();
    for h in 0..24 {
        let ts: Vec<&Trial> = aa_ok.iter().copied().filter(|t| t.hour() == h).collect();
        if ts.is_empty() {
            continue;
        }
        let cvs: Vec<f64> = ts.iter().map(|t| t.cv()).collect();
        hours.push(HourBucket {
            hour: h,
            false_positive: Rate::new(count(&ts, &is_fp), ts.len()),
            median_cv: cv_stats(&cvs).median,
        });
    }

    let mut by_job: BTreeMap<&str, Vec<&Trial>> = BTreeMap::new();
    for t in &aa_ok {
        by_job.entry(t.job.as_str()).or_default().push(t);
    }
    let medians: Vec<f64> = by_job
        .values()
        .map(|ts| cv_stats(&ts.iter().map(|t| t.cv()).collect::<Vec<_>>()).median)
        .collect();
    let job_spread = JobSpread {
        jobs: by_job.len(),
        min_median_cv: medians
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min)
            .min(f64::MAX),
        max_median_cv: medians.iter().copied().fold(0.0, f64::max),
        jobs_with_false_positive: by_job
            .values()
            .filter(|ts| ts.iter().any(|t| is_fp(t)))
            .count(),
    };
    let job_spread = if by_job.is_empty() {
        JobSpread {
            min_median_cv: 0.0,
            ..job_spread
        }
    } else {
        job_spread
    };

    RunnerSummary {
        runner: runner.to_owned(),
        probes: probes.iter().map(|p| (*p).clone()).collect(),
        false_positive,
        inconclusive,
        sensitive_false_positive,
        by_family,
        cells,
        power,
        hours,
        job_spread,
        errors,
    }
}

/// Aggregates trials and probes into a report, one summary per runner label.
pub fn aggregate(trials: &[Trial], probes: &[Probe]) -> Report {
    let mut labels: Vec<&str> = trials
        .iter()
        .map(|t| t.runner.as_str())
        .chain(probes.iter().map(|p| p.runner.as_str()))
        .collect();
    labels.sort_unstable();
    labels.dedup();
    let mut runners: Vec<RunnerSummary> = labels
        .into_iter()
        .map(|l| {
            let ts: Vec<&Trial> = trials.iter().filter(|t| t.runner == l).collect();
            let ps: Vec<&Probe> = probes.iter().filter(|p| p.runner == l).collect();
            summarize(l, &ts, &ps)
        })
        .collect();
    // Pooled view: individual runner types have few trials per cell, the pool has more.
    if runners.len() > 1 {
        let all: Vec<&Trial> = trials.iter().collect();
        let ps: Vec<&Probe> = probes.iter().collect();
        runners.push(summarize(POOLED, &all, &ps));
    }
    Report {
        runners,
        total_trials: trials.len(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn trial(runner: &str, kind: Kind, status: &str) -> Trial {
        Trial {
            runner: runner.into(),
            job: "j1".into(),
            ts: 10 * 3600,
            kind,
            scenario: "cpu".into(),
            scale: 1.0,
            effect: 0.0,
            config: "default".into(),
            metrics: vec!["cpu".into()],
            status: status.into(),
            exit_code: match status {
                "pass" => 0,
                "regression" => 1,
                "inconclusive" => 4,
                _ => 3,
            },
            regressed_kinds: if status == "regression" {
                vec!["wall".into(), "cpu_self".into()]
            } else {
                vec![]
            },
            hot_loop_found: false,
            cv_base: 0.02,
            cv_head: 0.04,
            duration_s: 10.0,
            error: None,
        }
    }

    #[test]
    fn rate_matches_counts_and_interval() {
        let r = Rate::new(1, 10);
        assert_eq!((r.k, r.n), (1, 10));
        assert!((r.rate - 0.1).abs() < 1e-12);
        assert!((r.lo - 0.002_529).abs() < 1e-4 && (r.hi - 0.445_017).abs() < 1e-4);
        let z = Rate::new(0, 0);
        assert_eq!((z.rate, z.lo, z.hi), (0.0, 0.0, 1.0));
    }

    #[test]
    fn quantile_interpolates() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(quantile(&v, 0.5), 3.0);
        assert_eq!(quantile(&v, 0.0), 1.0);
        assert_eq!(quantile(&v, 1.0), 5.0);
        assert!((quantile(&v, 0.9) - 4.6).abs() < 1e-12);
        assert_eq!(quantile(&[], 0.5), 0.0);
    }

    #[test]
    fn counts_false_positives_inconclusive_and_errors_separately() {
        let mut ts = Vec::new();
        for _ in 0..17 {
            ts.push(trial("r", Kind::Aa, "pass"));
        }
        ts.push(trial("r", Kind::Aa, "regression"));
        ts.push(trial("r", Kind::Aa, "inconclusive"));
        ts.push(trial("r", Kind::Aa, "inconclusive"));
        ts.push(trial("r", Kind::Aa, "error"));
        let rep = aggregate(&ts, &[]);
        let s = &rep.runners[0];
        assert_eq!(rep.total_trials, 21);
        assert_eq!((s.false_positive.k, s.false_positive.n), (1, 20));
        assert_eq!((s.inconclusive.k, s.inconclusive.n), (2, 20));
        assert_eq!(s.errors, 1);
        assert_eq!(s.by_family["cpu"].k, 1);
        assert_eq!(s.by_family["wall"].k, 1);
        assert_eq!(s.cells.len(), 1);
        assert_eq!(s.cells[0].errors, 1);
        assert!((s.cells[0].cv.median - 0.03).abs() < 1e-12);
    }

    #[test]
    fn families_are_counted_only_where_collected() {
        let mut a = trial("r", Kind::Aa, "pass");
        a.scenario = "alloc".into();
        a.metrics = vec!["cpu".into(), "alloc".into()];
        let mut b = trial("r", Kind::Aa, "regression");
        b.scenario = "alloc".into();
        b.metrics = vec!["cpu".into(), "alloc".into()];
        b.regressed_kinds = vec!["alloc_bytes".into()];
        let c = trial("r", Kind::Aa, "pass");
        let rep = aggregate(&[a, b, c], &[]);
        let f = &rep.runners[0].by_family;
        assert_eq!((f["alloc_bytes"].k, f["alloc_bytes"].n), (1, 2));
        assert_eq!((f["alloc_count"].k, f["alloc_count"].n), (0, 2));
        assert_eq!((f["cpu"].k, f["cpu"].n), (0, 3));
        assert_eq!(f["wall"].n, 3);
        assert!(!f.contains_key("lock"));
    }

    #[test]
    fn power_needs_the_injected_function_named() {
        let mut ts = Vec::new();
        for i in 0..10 {
            let mut t = trial("r", Kind::Power, if i < 6 { "regression" } else { "pass" });
            t.effect = 0.1;
            // One regression flagged the wrong thing and must not count as a detection.
            t.hot_loop_found = i < 5;
            ts.push(t);
        }
        let mut s = trial("r", Kind::Power, "regression");
        s.effect = 0.1;
        s.config = "sensitive".into();
        s.hot_loop_found = true;
        ts.push(s);
        let rep = aggregate(&ts, &[]);
        let p = &rep.runners[0].power;
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].config, "default");
        assert_eq!((p[0].detected.k, p[0].detected.n), (5, 10));
        assert_eq!((p[1].detected.k, p[1].detected.n), (1, 1));
        // Power trials never leak into the false-positive rate.
        assert_eq!(rep.runners[0].false_positive.n, 0);
    }

    #[test]
    fn sensitive_config_does_not_enter_the_default_false_positive_rate() {
        let mut t = trial("r", Kind::Aa, "regression");
        t.config = "sensitive".into();
        let rep = aggregate(&[t, trial("r", Kind::Aa, "pass")], &[]);
        assert_eq!(rep.runners[0].false_positive.n, 1);
        assert_eq!(rep.runners[0].false_positive.k, 0);
        let sf = &rep.runners[0].sensitive_false_positive;
        assert_eq!((sf.k, sf.n), (1, 1));
    }

    #[test]
    fn hours_and_job_spread() {
        let mut a = trial("r", Kind::Aa, "pass");
        a.ts = 3600 * 3;
        a.job = "a".into();
        a.cv_base = 0.01;
        a.cv_head = 0.01;
        let mut b = trial("r", Kind::Aa, "regression");
        b.ts = 3600 * 15 + 5;
        b.job = "b".into();
        b.cv_base = 0.10;
        b.cv_head = 0.20;
        let rep = aggregate(&[a, b], &[]);
        let s = &rep.runners[0];
        assert_eq!(s.hours.iter().map(|h| h.hour).collect::<Vec<_>>(), [3, 15]);
        assert_eq!(s.hours[1].false_positive.k, 1);
        assert!((s.hours[1].median_cv - 0.15).abs() < 1e-12);
        assert_eq!(s.job_spread.jobs, 2);
        assert!((s.job_spread.min_median_cv - 0.01).abs() < 1e-12);
        assert!((s.job_spread.max_median_cv - 0.15).abs() < 1e-12);
        assert_eq!(s.job_spread.jobs_with_false_positive, 1);
    }

    #[test]
    fn runners_are_kept_apart_and_sorted() {
        let rep = aggregate(
            &[
                trial("b", Kind::Aa, "pass"),
                trial("a", Kind::Aa, "regression"),
            ],
            &[],
        );
        assert_eq!(rep.runners[0].runner, "a");
        assert_eq!(rep.runners[0].false_positive.k, 1);
        assert_eq!(rep.runners[1].false_positive.k, 0);
        assert_eq!(rep.runners[2].runner, POOLED);
        assert_eq!(
            (
                rep.runners[2].false_positive.k,
                rep.runners[2].false_positive.n
            ),
            (1, 2)
        );
    }

    #[test]
    fn empty_input_gives_an_empty_report() {
        let rep = aggregate(&[], &[]);
        assert!(rep.runners.is_empty());
    }
}
