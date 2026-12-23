//! Human-readable terminal output.

use std::io::IsTerminal;

use blamegraph_core::analyze::{Outcome, Status, Verdict};
use blamegraph_core::report::{display_name, format_value};

/// Whether to colour output: off for `NO_COLOR`, dumb terminals and non-terminals.
pub fn use_color() -> bool {
    use_color_with(
        std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()),
        std::env::var("TERM").is_ok_and(|t| t == "dumb"),
        std::io::stdout().is_terminal(),
    )
}

/// Pure form of [`use_color`], for tests.
pub fn use_color_with(no_color: bool, dumb: bool, tty: bool) -> bool {
    !no_color && !dumb && tty
}

fn paint(s: &str, code: &str, color: bool) -> String {
    if color {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_owned()
    }
}

/// Renders a verdict for a terminal.
pub fn verdict_text(v: &Verdict, color: bool) -> String {
    let (label, code) = match v.status {
        Status::Pass => ("PASS", "32;1"),
        Status::Regression => ("REGRESSION", "31;1"),
        Status::Inconclusive => ("INCONCLUSIVE", "33;1"),
    };
    let mut s = format!("{} {}\n", paint(label, code, color), v.summary);
    for c in &v.culprits {
        s.push_str(&format!(
            "  {} {}: {} -> {} ({:.0}% of the shift){}\n",
            paint(&display_name(&c.name), "1", color),
            c.kind.label(),
            format_value(c.kind, c.base_median),
            format_value(c.kind, c.head_median),
            c.share * 100.0,
            if c.files.is_empty() {
                String::new()
            } else {
                format!(" likely in {}", c.files.join(", "))
            }
        ));
        if !c.via.is_empty() {
            let names: Vec<String> = c.via.iter().take(3).map(|n| display_name(n)).collect();
            let more = c.via.len().saturating_sub(3);
            s.push_str(&format!(
                "    via {}{}\n",
                names.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            ));
        }
    }
    for n in &v.notes {
        s.push_str(&format!("  note: {n}\n"));
    }
    let improved = v
        .findings
        .iter()
        .filter(|f| f.outcome == Outcome::Improved)
        .count();
    if improved > 0 {
        s.push_str(&format!("  {improved} metric(s) improved.\n"));
    }
    for w in &v.warnings {
        s.push_str(&format!("  warning: {w}\n"));
    }
    s.push_str(&format!(
        "  {} base / {} head runs, {} of {} metrics tested, FDR {}, seed {}\n",
        v.noise.runs_base, v.noise.runs_head, v.tested, v.examined, v.fdr, v.seed
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_rules() {
        assert!(use_color_with(false, false, true));
        assert!(!use_color_with(true, false, true));
        assert!(!use_color_with(false, true, true));
        assert!(!use_color_with(false, false, false));
    }

    #[test]
    fn paint_is_plain_without_color() {
        assert_eq!(paint("x", "31", false), "x");
        assert_eq!(paint("x", "31", true), "\x1b[31mx\x1b[0m");
    }
}
