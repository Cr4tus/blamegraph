//! Markdown rendering of a report.

use std::fmt::Write;

use crate::aggregate::{Rate, Report};

/// `3.2% (1.1-7.0%, 2/60)` for a rate.
pub fn pct(r: &Rate) -> String {
    if r.n == 0 {
        return "no data".to_owned();
    }
    format!(
        "{:.1}% [{:.1}, {:.1}] ({}/{})",
        r.rate * 100.0,
        r.lo * 100.0,
        r.hi * 100.0,
        r.k,
        r.n
    )
}

/// Renders the report. Rates are `rate [95% Clopper-Pearson interval] (k/n)`.
pub fn render(report: &Report) -> String {
    let mut s = String::from("# Calibration results\n\n");
    let _ = writeln!(
        s,
        "{} trials. Rates are written `rate [95% Clopper-Pearson interval] (events/trials)`.\n",
        report.total_trials
    );
    for r in &report.runners {
        let _ = writeln!(s, "## {}\n", r.runner);
        for p in &r.probes {
            let events: Vec<String> = p
                .events
                .iter()
                .map(|e| format!("{} {}", e.event, if e.ok { "ok" } else { "no" }))
                .collect();
            let _ = writeln!(
                s,
                "* job {}: image {} {}, kernel {}, {}, {}, {} CPUs, hypervisor {}, paranoid {}, {}; events: {}",
                p.job,
                p.image_os,
                p.image_version,
                p.kernel,
                p.arch,
                p.cpu_model,
                p.cpus,
                p.hypervisor,
                p.perf_event_paranoid,
                p.perf_version,
                events.join(", ")
            );
        }
        let _ = writeln!(
            s,
            "\nA/A at default thresholds: false positives {}, inconclusive {}, {} trials failed to run.\n",
            pct(&r.false_positive),
            pct(&r.inconclusive),
            r.errors
        );
        let _ = writeln!(
            s,
            "A/A with the sensitive thresholds (cpu only): false positives {}.\n",
            pct(&r.sensitive_false_positive)
        );
        let _ = writeln!(s, "| Metric family | False-positive rate |\n|---|---|");
        for (fam, rate) in &r.by_family {
            let _ = writeln!(s, "| {fam} | {} |", pct(rate));
        }
        let _ = writeln!(
            s,
            "\n| Scenario | Scale | False positives | Inconclusive | Wall CV median / p90 / max |\n|---|---:|---|---|---|"
        );
        for c in &r.cells {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {:.1}% / {:.1}% / {:.1}% |",
                c.scenario,
                c.scale,
                pct(&c.false_positive),
                pct(&c.inconclusive),
                c.cv.median * 100.0,
                c.cv.p90 * 100.0,
                c.cv.max * 100.0
            );
        }
        if !r.power.is_empty() {
            let _ = writeln!(
                s,
                "\n| Thresholds | Injected slowdown of `hot_loop` | Detected | Inconclusive |\n|---|---:|---|---|"
            );
            for p in &r.power {
                let _ = writeln!(
                    s,
                    "| {} | {:.0}% | {} | {} |",
                    p.config,
                    p.effect * 100.0,
                    pct(&p.detected),
                    pct(&p.inconclusive)
                );
            }
        }
        if !r.hours.is_empty() {
            let _ = writeln!(
                s,
                "\n| UTC hour | A/A false positives | Median wall CV |\n|---:|---|---:|"
            );
            for h in &r.hours {
                let _ = writeln!(
                    s,
                    "| {:02} | {} | {:.1}% |",
                    h.hour,
                    pct(&h.false_positive),
                    h.median_cv * 100.0
                );
            }
            let j = &r.job_spread;
            let _ = writeln!(
                s,
                "\nBetween jobs: {} jobs, median wall CV from {:.1}% to {:.1}%, {} with at least one false positive.\n",
                j.jobs,
                j.min_median_cv * 100.0,
                j.max_median_cv * 100.0,
                j.jobs_with_false_positive
            );
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregate::{aggregate, tests::trial};
    use crate::model::Kind;

    #[test]
    fn formats_rates() {
        assert_eq!(pct(&Rate::new(0, 0)), "no data");
        let p = pct(&Rate::new(1, 10));
        assert!(p.starts_with("10.0% [0.3, 44.5]"), "{p}");
        assert!(p.ends_with("(1/10)"));
    }

    #[test]
    fn renders_every_section() {
        let mut ts = vec![trial("ubuntu-latest", Kind::Aa, "pass")];
        let mut p = trial("ubuntu-latest", Kind::Power, "regression");
        p.effect = 0.05;
        p.hot_loop_found = true;
        ts.push(p);
        let md = render(&aggregate(&ts, &[]));
        for want in [
            "## ubuntu-latest",
            "| wall |",
            "| cpu | 1 |",
            "| default | 5% |",
            "| 10 |",
            "Between jobs: 1 jobs",
        ] {
            assert!(md.contains(want), "missing {want:?} in\n{md}");
        }
    }
}
