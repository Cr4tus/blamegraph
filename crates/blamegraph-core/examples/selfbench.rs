//! A small CPU-bound workload used to run blamegraph on itself in CI (see
//! `.github/workflows/dogfood.yml`): it builds synthetic runs and analyses them repeatedly.

use std::hint::black_box;

use blamegraph_core::analyze::analyze;
use blamegraph_core::config::{Config, Filter};
use blamegraph_core::testing::{rng, synthetic_run};

fn main() {
    let stacks: Vec<(String, f64)> = (0..200).map(|i| (format!("main;f{i}"), 0.05)).collect();
    let refs: Vec<(&str, f64)> = stacks.iter().map(|(s, v)| (s.as_str(), *v)).collect();
    let mut r = rng(1);
    let mut group = || -> Vec<_> {
        (0..10)
            .map(|_| synthetic_run(&mut r, &refs, 1000.0, 0.03, 0.01).metrics(&Filter::default()))
            .collect()
    };
    let (a, b) = (group(), group());
    let cfg = Config::default();
    let mut regressions = 0;
    for _ in 0..30 {
        regressions += analyze(black_box(&a), black_box(&b), &cfg).culprits.len();
    }
    println!("{regressions}");
}
