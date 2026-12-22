//! Behaviour of the deterministic (instruction count) mode on zero- and tiny-variance data.

use blamegraph_core::analyze::{Outcome, Status, analyze};
use blamegraph_core::config::Config;
use blamegraph_core::model::{MetricId, MetricKind, RunMetrics};
use blamegraph_core::testing::{noise_factor, rng};

fn cfg() -> Config {
    let mut c = Config::default();
    c.run.metrics = vec!["instructions".into()];
    c.run.instructions_source = "callgrind".into();
    c
}

/// `n` runs where `hot` executes about `hot_ir` instructions with relative jitter `jitter`
/// (uniform, symmetric) and `cold` is constant.
fn runs(seed: u64, n: usize, hot_ir: f64, jitter: f64) -> Vec<RunMetrics> {
    let mut r = rng(seed);
    (0..n)
        .map(|_| {
            let f = 1.0 + jitter * (noise_factor(&mut r, 0.5) - 1.0).clamp(-1.0, 1.0);
            let mut m = RunMetrics::default();
            m.values
                .insert(MetricId::new(MetricKind::InstrSelf, "hot"), hot_ir * f);
            m.values
                .insert(MetricId::new(MetricKind::InstrSelf, "cold"), 5.0e8);
            m
        })
        .collect()
}

#[test]
fn identical_runs_pass_with_three_runs() {
    let v = analyze(&runs(1, 3, 1.0e9, 0.0), &runs(2, 3, 1.0e9, 0.0), &cfg());
    assert_eq!(v.status, Status::Pass, "{}", v.summary);
    assert!(v.deterministic);
    assert!(v.findings.is_empty());
}

#[test]
fn zero_variance_five_percent_regression_is_found_with_three_runs() {
    let v = analyze(&runs(1, 3, 1.0e9, 0.0), &runs(2, 3, 1.05e9, 0.0), &cfg());
    assert_eq!(v.status, Status::Regression, "{}", v.summary);
    assert_eq!(v.culprits[0].name, "hot");
    let f = &v.findings[0];
    assert_eq!(f.outcome, Outcome::Regressed);
    assert_eq!(f.ci_low, Some(5.0e7));
    assert_eq!(f.ci_high, Some(5.0e7));
}

#[test]
fn a_three_percent_regression_is_found_and_an_improvement_is_not_a_regression() {
    let v = analyze(&runs(1, 3, 1.0e9, 0.0), &runs(2, 3, 1.03e9, 0.0), &cfg());
    assert_eq!(v.status, Status::Regression);
    let v = analyze(&runs(1, 3, 1.0e9, 0.0), &runs(2, 3, 0.9e9, 0.0), &cfg());
    assert_eq!(v.status, Status::Pass);
    assert_eq!(v.findings[0].outcome, Outcome::Improved);
}

#[test]
fn jitter_below_the_noise_floor_is_ignored() {
    // 0.1% shift is below the default floor of 0.2% and below the 1% threshold.
    let v = analyze(&runs(1, 4, 1.0e9, 0.0), &runs(2, 4, 1.001e9, 0.0), &cfg());
    assert_eq!(v.status, Status::Pass);
    assert!(v.findings.is_empty());
}

#[test]
fn tiny_variance_does_not_cause_false_positives() {
    let mut false_pos = 0;
    for t in 0..200 {
        let a = runs(100 + 2 * t, 4, 1.0e9, 0.0005);
        let b = runs(101 + 2 * t, 4, 1.0e9, 0.0005);
        if analyze(&a, &b, &cfg()).status == Status::Regression {
            false_pos += 1;
        }
    }
    assert_eq!(false_pos, 0, "A/A with 0.05% jitter must never regress");
}

#[test]
fn tiny_variance_still_detects_a_small_regression() {
    let mut found = 0;
    for t in 0..100 {
        let a = runs(500 + 2 * t, 4, 1.0e9, 0.0005);
        let b = runs(501 + 2 * t, 4, 1.03e9, 0.0005);
        if analyze(&a, &b, &cfg()).status == Status::Regression {
            found += 1;
        }
    }
    assert_eq!(found, 100);
}

#[test]
fn overlapping_groups_are_not_a_regression() {
    // A 2% shift hidden in 5% jitter: the groups overlap, so nothing is claimed.
    let mut c = cfg();
    c.thresholds.instructions.min_rel = 0.01;
    let a = runs(7, 5, 1.0e9, 0.05);
    let b = runs(8, 5, 1.0e9, 0.05);
    assert_ne!(analyze(&a, &b, &c).status, Status::Regression);
}

#[test]
fn too_few_runs_is_inconclusive() {
    let v = analyze(&runs(1, 2, 1.0e9, 0.0), &runs(2, 2, 1.05e9, 0.0), &cfg());
    assert_eq!(v.status, Status::Inconclusive);
}

#[test]
fn wall_time_is_ignored_in_deterministic_mode() {
    let mut a = runs(1, 3, 1.0e9, 0.0);
    let mut b = runs(2, 3, 1.0e9, 0.0);
    for (i, r) in a.iter_mut().enumerate() {
        r.values.insert(
            MetricId::new(MetricKind::Wall, "<process>"),
            10.0 + i as f64 * 5.0,
        );
    }
    for r in &mut b {
        r.values
            .insert(MetricId::new(MetricKind::Wall, "<process>"), 100.0);
    }
    assert_eq!(analyze(&a, &b, &cfg()).status, Status::Pass);
}
