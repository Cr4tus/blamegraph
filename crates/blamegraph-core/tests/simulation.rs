//! Seeded Monte-Carlo checks of the false-positive rate and the detection power at the
//! documented run counts. All randomness is seeded, so the results are reproducible.

use blamegraph_core::analyze::{Status, analyze};
use blamegraph_core::config::{Config, Filter};
use blamegraph_core::model::RunMetrics;
use blamegraph_core::testing::{rng, synthetic_run};

const BASE: [(&str, f64); 6] = [
    ("main;parse", 1.0),
    ("main;hot_loop", 2.0),
    ("main;hot_loop;checksum", 1.0),
    ("main;io", 0.5),
    ("main;alloc_heavy", 0.8),
    ("main;idle", 0.2),
];

fn group(seed: u64, n: usize, stacks: &[(&str, f64)], cv: f64, drift: f64) -> Vec<RunMetrics> {
    let mut r = rng(seed);
    (0..n)
        .map(|_| synthetic_run(&mut r, stacks, 1000.0, cv, drift).metrics(&Filter::default()))
        .collect()
}

fn with_hot_loop(secs: f64) -> Vec<(&'static str, f64)> {
    BASE.iter()
        .map(|&(s, v)| {
            if s == "main;hot_loop" {
                (s, secs)
            } else {
                (s, v)
            }
        })
        .collect()
}

#[test]
fn a_a_false_positive_rate_stays_near_fdr() {
    let cfg = Config::default();
    let trials = 400;
    let mut flagged = 0;
    for t in 0..trials {
        let a = group(1000 + 2 * t, 10, &BASE, 0.05, 0.03);
        let b = group(1001 + 2 * t, 10, &BASE, 0.05, 0.03);
        if analyze(&a, &b, &cfg).status == Status::Regression {
            flagged += 1;
        }
    }
    let rate = f64::from(flagged as u32) / trials as f64;
    eprintln!("A/A false-positive rate: {rate:.4} over {trials} trials");
    // Under the global null BH bounds the chance of any rejection by the FDR, 0.05; the
    // practical-effect threshold makes it smaller. Allow Monte-Carlo slack.
    assert!(rate <= 0.06, "false-positive rate {rate}");
}

fn power(true_increase: f64, runs: usize, trials: u64) -> f64 {
    let cfg = Config::default();
    let head = with_hot_loop(2.0 * (1.0 + true_increase));
    let mut hits = 0;
    for t in 0..trials {
        let a = group(5000 + 2 * t, runs, &BASE, 0.05, 0.03);
        let b = group(5001 + 2 * t, runs, &head, 0.05, 0.03);
        let v = analyze(&a, &b, &cfg);
        if v.status == Status::Regression
            && v.culprits.first().is_some_and(|c| c.name == "hot_loop")
        {
            hits += 1;
        }
    }
    f64::from(hits as u32) / trials as f64
}

#[test]
fn detects_a_20_percent_regression_with_ten_runs() {
    let p = power(0.20, 10, 100);
    eprintln!("power at +20% with 10 runs: {p:.2}");
    assert!(p >= 0.95, "power {p}");
}

#[test]
fn detects_a_15_percent_regression_with_twenty_runs() {
    let p = power(0.15, 20, 100);
    eprintln!("power at +15% with 20 runs: {p:.2}");
    assert!(p >= 0.90, "power {p}");
}

#[test]
fn changes_below_the_practical_threshold_are_not_flagged() {
    // +5% on hot_loop is under the default 10% CPU threshold.
    let p = power(0.05, 20, 100);
    assert!(p <= 0.02, "flagged {p}");
}
