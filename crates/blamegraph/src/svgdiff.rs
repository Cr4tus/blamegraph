//! Differential flamegraph (SVG) from two sets of runs.

use blamegraph_core::folded::Folded;
use blamegraph_core::model::RunData;
use inferno::differential;
use inferno::flamegraph::{self, Options};

use crate::error::CliError;

/// Sums the CPU profiles of a group of runs. Returns `None` if no run has CPU data.
pub fn merge_cpu(runs: &[RunData]) -> Option<Folded> {
    let mut any = false;
    let mut out = Folded::new();
    for r in runs {
        if let Some(c) = &r.cpu {
            any = true;
            for (s, w) in c.iter() {
                out.add(s, w);
            }
        }
    }
    any.then_some(out)
}

/// Renders the differential flamegraph. Red means more samples in head, blue fewer.
pub fn render(
    base: &[RunData],
    head: &[RunData],
    title: &str,
) -> Result<Option<Vec<u8>>, CliError> {
    let (Some(b), Some(h)) = (merge_cpu(base), merge_cpu(head)) else {
        return Ok(None);
    };
    if b.is_empty() && h.is_empty() {
        return Ok(None);
    }
    let io = |e: std::io::Error| CliError::Env(format!("cannot render flamegraph: {e}"));
    let (bt, ht) = (b.to_text(), h.to_text());
    let mut diff = Vec::new();
    // Normalising keeps colours meaningful when the two groups have different totals.
    let dopts = differential::Options {
        normalize: true,
        strip_hex: false,
    };
    differential::from_readers(dopts, bt.as_bytes(), ht.as_bytes(), &mut diff).map_err(io)?;
    let mut opts = Options::default();
    opts.title = title.to_owned();
    opts.count_name = "samples".to_owned();
    let mut svg = Vec::new();
    flamegraph::from_reader(&mut opts, &diff[..], &mut svg).map_err(io)?;
    Ok(Some(svg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> RunData {
        RunData {
            cpu: Some(Folded::parse(text).unwrap()),
            ..RunData::default()
        }
    }

    #[test]
    fn renders_svg_mentioning_functions() {
        let svg = render(
            &[run("main;a 10\nmain;b 10\n")],
            &[run("main;a 30\nmain;b 10\n")],
            "t",
        )
        .unwrap()
        .unwrap();
        let s = String::from_utf8(svg).unwrap();
        assert!(s.starts_with("<?xml") || s.contains("<svg"));
        assert!(s.contains("main") && s.contains("samples"));
    }

    #[test]
    fn hostile_function_names_cannot_inject_markup() {
        // Function names come from the profiled program, which on a pull request is untrusted.
        let evil = "<script>alert(1)</script>\"onload=\"x";
        let svg = render(
            &[run(&format!("main;{evil} 10\nmain;b 10\n"))],
            &[run(&format!("main;{evil} 30\nmain;b 10\n"))],
            "t<img src=x>",
        )
        .unwrap()
        .unwrap();
        let s = String::from_utf8(svg).unwrap();
        // The graph carries its own script for zooming, so look for the payload, not the tag.
        assert!(!s.contains("<script>alert"), "payload was not escaped");
        assert!(
            s.contains("&lt;script&gt;alert"),
            "name should appear escaped"
        );
        assert!(!s.contains("<img"));
        assert!(!s.contains("\"onload=\""));
    }

    #[test]
    fn no_cpu_data_gives_none() {
        assert!(
            render(&[RunData::default()], &[RunData::default()], "t")
                .unwrap()
                .is_none()
        );
        assert!(render(&[run("")], &[run("")], "t").unwrap().is_none());
    }

    #[test]
    fn merge_sums_runs() {
        let m = merge_cpu(&[run("a 1\n"), run("a 2\n")]).unwrap();
        assert_eq!(m.total(), 3);
    }
}
