use blamegraph_core::analyze::analyze;
use blamegraph_core::config::{Config, Filter};
use blamegraph_core::folded::Folded;
use blamegraph_core::perfscript::{ScriptOptions, parse_perf_script};
use blamegraph_core::stats::mann_whitney;
use blamegraph_core::testing::{rng, synthetic_run};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

fn bench(c: &mut Criterion) {
    let sample = "p 1 1.0: 1 cpu-clock:\n\t 1 a::b+0x1 (x)\n\t 2 a+0x2 (x)\n\t 3 main+0x3 (x)\n\n"
        .repeat(50_000);
    c.bench_function("parse_perf_script_50k_samples", |b| {
        b.iter(|| parse_perf_script(black_box(&sample), ScriptOptions::default()))
    });
    let folded = parse_perf_script(&sample, ScriptOptions::default()).to_text();
    c.bench_function("parse_folded", |b| {
        b.iter(|| Folded::parse(black_box(&folded)))
    });
    let x: Vec<f64> = (0..20).map(|i| f64::from(i) * 1.1).collect();
    let y: Vec<f64> = (0..20).map(|i| f64::from(i) * 1.1 + 5.0).collect();
    c.bench_function("mann_whitney_exact_20x20", |b| {
        b.iter(|| mann_whitney(black_box(&x), black_box(&y)))
    });

    let stacks: Vec<(String, f64)> = (0..300).map(|i| (format!("main;f{i}"), 0.1)).collect();
    let refs: Vec<(&str, f64)> = stacks.iter().map(|(s, v)| (s.as_str(), *v)).collect();
    let mut r = rng(1);
    let mk = |r: &mut _| -> Vec<_> {
        (0..10)
            .map(|_| synthetic_run(r, &refs, 1000.0, 0.03, 0.01).metrics(&Filter::default()))
            .collect()
    };
    let (a, b) = (mk(&mut r), mk(&mut r));
    c.bench_function("analyze_300_functions_10_runs", |bch| {
        bch.iter(|| analyze(black_box(&a), black_box(&b), &Config::default()))
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
