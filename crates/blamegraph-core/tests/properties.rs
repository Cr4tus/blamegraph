use blamegraph_core::analyze::{Status, analyze};
use blamegraph_core::config::Config;
use blamegraph_core::folded::Folded;
use blamegraph_core::model::{MetricId, MetricKind, RunMetrics, parse_latencies};
use blamegraph_core::perfscript::{ScriptOptions, parse_perf_script};
use blamegraph_core::stats::{benjamini_hochberg, hodges_lehmann, mann_whitney};
use proptest::prelude::*;

fn sample() -> impl Strategy<Value = Vec<f64>> {
    prop::collection::vec(0.0f64..1000.0, 1..14)
}

fn runs_from(values: &[f64]) -> Vec<RunMetrics> {
    values
        .iter()
        .map(|v| {
            let mut r = RunMetrics::default();
            r.values
                .insert(MetricId::new(MetricKind::Wall, "<process>"), *v);
            r.values.insert(MetricId::new(MetricKind::CpuSelf, "f"), *v);
            r
        })
        .collect()
}

proptest! {
    #[test]
    fn p_value_in_unit_interval(x in sample(), y in sample()) {
        let r = mann_whitney(&x, &y);
        prop_assert!((0.0..=1.0).contains(&r.p), "{}", r.p);
    }

    #[test]
    fn p_value_is_symmetric(x in sample(), y in sample()) {
        let (a, b) = (mann_whitney(&x, &y), mann_whitney(&y, &x));
        prop_assert!((a.p - b.p).abs() < 1e-9);
        prop_assert!((a.u + b.u - (x.len() * y.len()) as f64).abs() < 1e-9);
    }

    #[test]
    fn p_value_is_scale_and_shift_invariant(x in sample(), y in sample(), c in 0.5f64..50.0, d in -100.0f64..100.0) {
        let scaled = |v: &[f64]| v.iter().map(|a| a * c + d).collect::<Vec<_>>();
        let (a, b) = (mann_whitney(&x, &y), mann_whitney(&scaled(&x), &scaled(&y)));
        prop_assert!((a.p - b.p).abs() < 1e-6, "{} vs {}", a.p, b.p);
    }

    #[test]
    fn hodges_lehmann_equivariance(x in sample(), y in sample(), c in 0.5f64..20.0, d in -50.0f64..50.0) {
        let base = hodges_lehmann(&x, &y);
        let shifted = hodges_lehmann(
            &x.iter().map(|v| v + d).collect::<Vec<_>>(),
            &y.iter().map(|v| v + d).collect::<Vec<_>>(),
        );
        prop_assert!((base - shifted).abs() < 1e-9);
        let scaled = hodges_lehmann(
            &x.iter().map(|v| v * c).collect::<Vec<_>>(),
            &y.iter().map(|v| v * c).collect::<Vec<_>>(),
        );
        prop_assert!((base * c - scaled).abs() < 1e-6 * (1.0 + scaled.abs()));
    }

    #[test]
    fn identical_groups_are_never_flagged(x in prop::collection::vec(0.1f64..100.0, 5..15)) {
        let a = runs_from(&x);
        let v = analyze(&a, &a, &Config::default());
        prop_assert!(v.findings.is_empty());
        prop_assert!(v.culprits.is_empty());
        prop_assert_ne!(v.status, Status::Regression);
    }

    #[test]
    fn bh_never_rejects_more_than_raw_p(p in prop::collection::vec(0.0f64..=1.0, 1..60), alpha in 0.001f64..0.5) {
        let q = benjamini_hochberg(&p);
        for (pi, qi) in p.iter().zip(&q) {
            prop_assert!(qi >= &(pi - 1e-12) && *qi <= 1.0);
        }
        let raw = p.iter().filter(|&&v| v <= alpha).count();
        let adj = q.iter().filter(|&&v| v <= alpha).count();
        prop_assert!(adj <= raw);
        // Order preserving: a smaller p never has a larger q.
        for i in 0..p.len() { for j in 0..p.len() {
            if p[i] < p[j] { prop_assert!(q[i] <= q[j] + 1e-12); }
        }}
    }

    #[test]
    fn folded_round_trips(stacks in prop::collection::vec(("[a-z_:]{1,8}(;[a-z_:]{1,8}){0,4}", 1u64..10_000), 0..20)) {
        let mut f = Folded::new();
        for (s, w) in &stacks { f.add(s, *w); }
        let again = Folded::parse(&f.to_text()).unwrap();
        prop_assert_eq!(again, f);
    }

    #[test]
    fn inclusive_is_at_least_self(stacks in prop::collection::vec(("[a-d](;[a-d]){0,5}", 1u64..100), 1..15)) {
        let mut f = Folded::new();
        for (s, w) in &stacks { f.add(s, *w); }
        let (own, incl) = (f.self_counts(), f.inclusive_counts());
        for (name, n) in own { prop_assert!(incl[&name] >= n); }
        prop_assert!(incl.values().all(|&v| v <= f.total()));
    }

    #[test]
    fn parsers_never_panic(s in "\\PC{0,300}") {
        let _ = Folded::parse(&s);
        let _ = parse_latencies(&s);
        let _ = parse_perf_script(&s, ScriptOptions::default());
    }
}
