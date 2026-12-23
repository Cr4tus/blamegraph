//! Renders a [`Verdict`] as Markdown, JSON or SARIF.

use serde_json::json;

use crate::analyze::{Driver, Finding, Outcome, Status, Verdict};
use crate::model::MetricKind;

/// Hidden marker at the top of the Markdown report; lets CI find and update its own comment.
pub const COMMENT_MARKER: &str = "<!-- blamegraph -->";

/// Formats a metric value with a unit that suits its magnitude.
pub fn format_value(kind: MetricKind, v: f64) -> String {
    match kind.unit() {
        "s" if v.abs() < 1.0 => format!("{:.1} ms", v * 1000.0),
        "s" => format!("{v:.3} s"),
        "ms" => format!("{v:.3} ms"),
        "B" => {
            let a = v.abs();
            if a >= 1024.0 * 1024.0 {
                format!("{:.2} MiB", v / 1024.0 / 1024.0)
            } else if a >= 1024.0 {
                format!("{:.1} KiB", v / 1024.0)
            } else {
                format!("{v:.0} B")
            }
        }
        _ => format!("{v:.0}"),
    }
}

fn format_shift(kind: MetricKind, v: f64) -> String {
    let sign = if v >= 0.0 { "+" } else { "-" };
    format!("{sign}{}", format_value(kind, v.abs()))
}

fn percent(f: &Finding) -> String {
    match f.rel_change {
        Some(r) => format!(
            "{}{:.1}%",
            if f.shift >= 0.0 { "+" } else { "-" },
            r * 100.0
        ),
        None => "new".to_owned(),
    }
}

/// Longest function name shown in a table or terminal line, in characters.
const MAX_NAME: usize = 110;

/// Shortens a function name for display: long generic argument lists become `<…>` and a name
/// that is still too long loses its middle. The full name stays in the JSON output.
pub fn display_name(name: &str) -> String {
    let s = collapse_generics(name, true);
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= MAX_NAME {
        return s;
    }
    let head: String = chars[..MAX_NAME * 2 / 3].iter().collect();
    let tail: String = chars[chars.len() - MAX_NAME / 3..].iter().collect();
    format!("{head}…{tail}")
}

/// Replaces long `<...>` groups by `<…>`. A name that starts with `<` is the `<Type as Trait>`
/// form of an impl method: its brackets are kept and the groups inside them are shortened.
fn collapse_generics(s: &str, top: bool) -> String {
    const SHORT: usize = 12;
    let bytes = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    let mut plain = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        // Find the matching '>', ignoring the '>' of `->`.
        let mut depth = 0usize;
        let mut j = i;
        let mut close = None;
        while j < bytes.len() {
            match bytes[j] {
                b'<' => depth += 1,
                b'>' if j > 0 && bytes[j - 1] == b'-' => {}
                b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(j);
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        let Some(close) = close else { break };
        out.push_str(&s[plain..i]);
        let inner = &s[i + 1..close];
        if top && i == 0 {
            out.push('<');
            out.push_str(&collapse_generics(inner, false));
            out.push('>');
        } else if inner.chars().count() <= SHORT {
            out.push_str(&s[i..=close]);
        } else {
            out.push_str("<…>");
        }
        i = close + 1;
        plain = i;
    }
    out.push_str(&s[plain..]);
    out
}

/// "via `a`, `b` and 2 more" for the library functions a culprit's cost came through.
fn via_text(via: &[String]) -> String {
    let shown: Vec<String> = via.iter().take(3).map(|n| cell(&display_name(n))).collect();
    let more = via.len().saturating_sub(3);
    if more > 0 {
        format!("via {} and {more} more", shown.join(", "))
    } else {
        format!("via {}", shown.join(", "))
    }
}

fn cell(s: &str) -> String {
    format!("`{}`", s.replace('|', "\\|").replace('`', "'"))
}

/// Status headline without decoration.
fn headline(s: Status) -> &'static str {
    match s {
        Status::Pass => "PASS",
        Status::Regression => "REGRESSION",
        Status::Inconclusive => "INCONCLUSIVE",
    }
}

/// Renders the pull-request comment.
///
/// `max_rows` limits the findings table. `image_url`, if given, is embedded as the diff
/// flamegraph.
pub fn markdown(v: &Verdict, max_rows: usize, image_url: Option<&str>) -> String {
    let mut s = String::new();
    s.push_str(COMMENT_MARKER);
    s.push_str(&format!(
        "\n### blamegraph: {}\n\n{}\n\n",
        headline(v.status),
        v.summary
    ));
    for w in &v.warnings {
        s.push_str(&format!("> **Warning:** {w}\n\n"));
    }
    if !v.notes.is_empty() {
        for n in &v.notes {
            s.push_str(&format!("> **Note:** {}\n", n.replace(['\n', '\r'], " ")));
        }
        s.push('\n');
    }

    if !v.culprits.is_empty() {
        s.push_str("**Likely culprits**\n\n");
        s.push_str(
            "| Function | Metric | Base | Head | Change | Share of shift | Changed files |\n",
        );
        s.push_str("|---|---|---:|---:|---:|---:|---|\n");
        for c in v.culprits.iter().take(max_rows) {
            // A row with library callees counts their time, so its change comes from its own
            // base and head values rather than from the function's self-time finding.
            let (shift, pct) = if c.via.is_empty() {
                let pct = v
                    .findings
                    .iter()
                    .find(|f| f.kind == c.kind && f.name == c.name)
                    .map_or_else(String::new, percent);
                (c.shift, pct)
            } else {
                let d = c.head_median - c.base_median;
                let pct = if c.base_median > 0.0 {
                    format!(
                        "{}{:.1}%",
                        if d >= 0.0 { "+" } else { "-" },
                        d.abs() / c.base_median * 100.0
                    )
                } else {
                    "new".to_owned()
                };
                (d, pct)
            };
            let files = if c.files.is_empty() {
                "n/a".to_owned()
            } else {
                c.files
                    .iter()
                    .map(|f| cell(f))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let name = if c.via.is_empty() {
                cell(&display_name(&c.name))
            } else {
                format!(
                    "{}<br><sub>{}</sub>",
                    cell(&display_name(&c.name)),
                    via_text(&c.via)
                )
            };
            s.push_str(&format!(
                "| {} | {} | {} | {} | {} ({}) | {:.0}% | {} |\n",
                name,
                c.kind.label(),
                format_value(c.kind, c.base_median),
                format_value(c.kind, c.head_median),
                format_shift(c.kind, shift),
                pct,
                c.share * 100.0,
                files
            ));
        }
        s.push('\n');
    }

    if let Some(url) = image_url {
        s.push_str(&format!("![Differential flamegraph]({url})\n\n"));
    }

    let rest: Vec<&Finding> = v
        .findings
        .iter()
        .filter(|f| f.outcome != Outcome::Fluctuation)
        .collect();
    if !rest.is_empty() {
        s.push_str("<details><summary>All confirmed changes</summary>\n\n");
        s.push_str(
            "| Function | Metric | Base median | Head median | Shift (CI) | q-value | Verdict |\n",
        );
        s.push_str("|---|---|---:|---:|---:|---:|---|\n");
        for f in rest.iter().take(max_rows) {
            let ci = match (f.ci_low, f.ci_high) {
                (Some(lo), Some(hi)) => format!(
                    "{} [{}, {}]",
                    format_shift(f.kind, f.shift),
                    format_shift(f.kind, lo),
                    format_shift(f.kind, hi)
                ),
                _ => format_shift(f.kind, f.shift),
            };
            let verdict = match (f.outcome, f.driver) {
                (Outcome::Regressed, Some(Driver::CalleeDriven)) => "regressed (callee-driven)",
                (Outcome::Regressed, _) => "regressed",
                (Outcome::Improved, _) => "improved",
                (Outcome::Fluctuation, _) => "fluctuation",
            };
            s.push_str(&format!(
                "| {} | {} | {} | {} | {} | {:.4} | {} |\n",
                cell(&display_name(&f.name)),
                f.kind.label(),
                format_value(f.kind, f.base_median),
                format_value(f.kind, f.head_median),
                ci,
                f.q,
                verdict
            ));
        }
        if rest.len() > max_rows {
            s.push_str(&format!("\n{} more not shown.\n", rest.len() - max_rows));
        }
        s.push_str("\n</details>\n\n");
    }

    let fluct = v
        .findings
        .iter()
        .filter(|f| f.outcome == Outcome::Fluctuation)
        .count();
    s.push_str(&format!(
        "<sub>{} base and {} head runs, interleaved. {} of {} metrics passed the practical \
         threshold and were tested; {} of those looked large but were not statistically \
         distinguishable from noise. Mann-Whitney U with Benjamini-Hochberg at FDR {}, \
         {:.0}% bootstrap interval, seed {}. Wall-time CV {:.1}% base, {:.1}% head.</sub>\n",
        v.noise.runs_base,
        v.noise.runs_head,
        v.tested,
        v.examined,
        fluct,
        v.fdr,
        v.confidence * 100.0,
        v.seed,
        v.noise.cv_base * 100.0,
        v.noise.cv_head * 100.0,
    ));
    s
}

/// Renders the verdict as pretty JSON.
pub fn json(v: &Verdict) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
}

/// Renders confirmed regressions as a SARIF 2.1.0 log.
///
/// SARIF needs source locations; where changed files are known they are used, otherwise the
/// result has no location, which the format allows.
pub fn sarif(v: &Verdict) -> String {
    let results: Vec<_> = v
        .culprits
        .iter()
        .map(|c| {
            let locations: Vec<_> = c
                .files
                .iter()
                .map(|f| json!({"physicalLocation": {"artifactLocation": {"uri": f}}}))
                .collect();
            json!({
                "ruleId": "blamegraph/regression",
                "level": "error",
                "message": {"text": format!(
                    "{} regressed: {} {} -> {} ({} of the total shift).",
                    display_name(&c.name), c.kind.label(),
                    format_value(c.kind, c.base_median),
                    format_value(c.kind, c.head_median),
                    format!("{:.0}%", c.share * 100.0)
                )},
                "locations": locations,
            })
        })
        .collect();
    let log = json!({
        "version": "2.1.0",
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "runs": [{
            "tool": {"driver": {
                "name": "blamegraph",
                "informationUri": "https://github.com/Cr4tus/blamegraph",
                "rules": [{
                    "id": "blamegraph/regression",
                    "shortDescription": {"text": "Statistically confirmed performance regression"}
                }]
            }},
            "results": results,
        }]
    });
    serde_json::to_string_pretty(&log).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::{Noise, analyze};
    use crate::config::{Config, Filter};
    use crate::testing::{rng, synthetic_run};

    fn sample_verdict() -> Verdict {
        let base = [
            ("main;parse", 1.0),
            ("main;hot_loop", 2.0),
            ("main;io", 0.5),
        ];
        let head = [
            ("main;parse", 1.0),
            ("main;hot_loop", 2.8),
            ("main;io", 0.5),
        ];
        let mk = |seed, stacks: &[(&str, f64)]| {
            let mut r = rng(seed);
            (0..10)
                .map(|_| {
                    synthetic_run(&mut r, stacks, 1000.0, 0.02, 0.01).metrics(&Filter::default())
                })
                .collect::<Vec<_>>()
        };
        let mut v = analyze(&mk(1, &base), &mk(2, &head), &Config::default());
        v.culprits[0].files = vec!["src/hot.rs".into()];
        v
    }

    #[test]
    fn notes_are_rendered_and_old_verdicts_without_notes_still_load() {
        let mut v = sample_verdict();
        assert!(!markdown(&v, 10, None).contains("Note:"));
        v.notes = vec!["allocation metric unavailable: Go | runtime".into()];
        let md = markdown(&v, 10, None);
        assert!(
            md.contains("> **Note:** allocation metric unavailable: Go | runtime\n"),
            "{md}"
        );
        let mut json: serde_json::Value = serde_json::from_str(&json(&v)).unwrap();
        json.as_object_mut().unwrap().remove("notes");
        let back: Verdict = serde_json::from_value(json).unwrap();
        assert!(back.notes.is_empty());
    }

    #[test]
    fn markdown_snapshot() {
        insta::assert_snapshot!(markdown(
            &sample_verdict(),
            10,
            Some("https://example.invalid/diff.svg")
        ));
    }

    #[test]
    fn long_generic_names_are_shortened() {
        let long = "<core::str::iter::Split<char> as core::iter::traits::iterator::Iterator>::try_fold::<core::num::nonzero::NonZero<usize>, <core::str::iter::Split<char> as core::iter::traits::iterator::Iterator::advance_by::SpecAdvanceBy>::spec_advance_by::{closure#0}, core::option::Option<core::num::nonzero::NonZero<usize>>>";
        assert_eq!(
            display_name(long),
            "<core::str::iter::Split<char> as core::iter::traits::iterator::Iterator>::try_fold::<…>"
        );
        // Short names and short generics are untouched.
        assert_eq!(display_name("logstat::field"), "logstat::field");
        assert_eq!(
            display_name("alloc::vec::Vec<u8>::push"),
            "alloc::vec::Vec<u8>::push"
        );
        assert_eq!(
            display_name("<alloc::vec::Vec<T> as core::ops::drop::Drop>::drop"),
            "<alloc::vec::Vec<T> as core::ops::drop::Drop>::drop"
        );
        // An arrow is not a bracket, and unbalanced input is left alone.
        assert_eq!(display_name("f::<fn(u8) -> u8>"), "f::<fn(u8) -> u8>");
        assert_eq!(display_name("a<b"), "a<b");
    }

    #[test]
    fn a_name_without_generics_that_is_too_long_loses_its_middle() {
        let name = "a::".repeat(80);
        let d = display_name(&name);
        assert!(d.chars().count() <= MAX_NAME + 1, "{}", d.chars().count());
        assert!(d.contains('…'));
    }

    #[test]
    fn a_row_with_library_callees_takes_its_change_from_its_own_values() {
        let mut v = sample_verdict();
        v.culprits[0].via = vec!["memchr".into()];
        v.culprits[0].base_median = 0.2;
        v.culprits[0].head_median = 0.3;
        v.culprits[0].shift = 0.01;
        let md = markdown(&v, 10, None);
        assert!(md.contains("+100.0 ms (+50.0%)"), "{md}");
        v.culprits[0].base_median = 0.0;
        assert!(markdown(&v, 10, None).contains("(new)"));
    }

    #[test]
    fn via_is_rendered_under_the_function() {
        let mut v = sample_verdict();
        v.culprits[0].via = vec!["core::slice::memchr".into(), "memcmp".into()];
        let md = markdown(&v, 10, None);
        assert!(
            md.contains("<br><sub>via `core::slice::memchr`, `memcmp`</sub>"),
            "{md}"
        );
        v.culprits[0].via = (0..5).map(|i| format!("lib{i}")).collect();
        assert!(markdown(&v, 10, None).contains("and 2 more"));
    }

    #[test]
    fn markdown_has_marker_and_escapes_pipes() {
        let mut v = sample_verdict();
        v.culprits[0].name = "a|b".into();
        let md = markdown(&v, 10, None);
        assert!(md.starts_with(COMMENT_MARKER));
        assert!(md.contains("`a\\|b`"));
        assert!(!md.contains("![Differential"));
    }

    #[test]
    fn markdown_pass_has_no_culprit_table() {
        let mut v = sample_verdict();
        v.culprits.clear();
        v.findings.clear();
        v.status = Status::Pass;
        v.summary = "Pass: no metric got significantly worse.".into();
        let md = markdown(&v, 10, None);
        assert!(md.contains("PASS") && !md.contains("Likely culprits"));
    }

    #[test]
    fn json_round_trips() {
        let v = sample_verdict();
        let back: Verdict = serde_json::from_str(&json(&v)).unwrap();
        assert_eq!(back, v);
    }

    #[test]
    fn sarif_has_one_result_per_culprit() {
        let v = sample_verdict();
        let log: serde_json::Value = serde_json::from_str(&sarif(&v)).unwrap();
        assert_eq!(log["version"], "2.1.0");
        assert_eq!(
            log["runs"][0]["results"].as_array().unwrap().len(),
            v.culprits.len()
        );
        assert_eq!(
            log["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
            "src/hot.rs"
        );
    }

    #[test]
    fn value_formatting() {
        assert_eq!(format_value(MetricKind::CpuSelf, 0.0123), "12.3 ms");
        assert_eq!(format_value(MetricKind::CpuSelf, 2.0), "2.000 s");
        assert_eq!(format_value(MetricKind::AllocBytes, 2048.0), "2.0 KiB");
        assert_eq!(
            format_value(MetricKind::AllocBytes, 3.0 * 1024.0 * 1024.0),
            "3.00 MiB"
        );
        assert_eq!(format_value(MetricKind::AllocCount, 12.0), "12");
        assert_eq!(format_value(MetricKind::LatencyP99, 1.5), "1.500 ms");
    }

    #[test]
    fn noise_struct_is_serializable() {
        let n = sample_verdict().noise;
        let s = serde_json::to_string(&n).unwrap();
        assert_eq!(serde_json::from_str::<Noise>(&s).unwrap(), n);
    }
}
