//! Compare and report steps, shared by the `compare`, `report` and `gate` commands.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use blamegraph_core::analyze::{Verdict, analyze};
use blamegraph_core::attribute::attribute_culprits;
use blamegraph_core::changes::{attach_files, parse_unified_diff};
use blamegraph_core::config::Config;
use blamegraph_core::folded::Folded;
use blamegraph_core::model::RunData;
use blamegraph_core::report;
use blamegraph_core::stacks::{apply_quality, assess};
use serde::{Deserialize, Serialize};

use crate::error::{CliError, io_error};
use crate::store::{self, Side};
use crate::svgdiff;

/// Where the compared runs came from, saved so `report` can find them again.
#[derive(Debug, Serialize, Deserialize)]
pub struct Inputs {
    /// Base run directory.
    pub base: PathBuf,
    /// Head run directory.
    pub head: PathBuf,
    /// Whether the base came from a stored baseline.
    pub baseline_mode: bool,
}

/// Optional git range used to map regressions to changed files.
pub struct GitRange {
    /// Base revision.
    pub base: String,
    /// Head revision.
    pub head: String,
}

/// Loads both sides, analyses them and writes `verdict.json` and `inputs.json` to `out`.
pub fn compare(
    base: &Path,
    head: &Path,
    baseline_mode: bool,
    cfg: &Config,
    git: Option<&GitRange>,
    out: &Path,
) -> Result<(Verdict, Vec<String>), CliError> {
    let base_runs = store::read_side(base, Side::Base, baseline_mode)?;
    let head_runs = store::read_side(head, Side::Head, false)?;
    let mut notes = Vec::new();
    let to_metrics = |r: &[RunData]| r.iter().map(|d| d.metrics(&cfg.filter)).collect::<Vec<_>>();
    let mut verdict = analyze(&to_metrics(&base_runs), &to_metrics(&head_runs), cfg);
    // Blame the caller in the program's own code, not the library function that got slower.
    attribute_culprits(&mut verdict, &base_runs, &head_runs);
    if cfg.quality.action != "off" && cfg.wants("cpu") {
        let mut all = Folded::new();
        for run in base_runs.iter().chain(&head_runs) {
            if let Some(c) = &run.cpu {
                for (stack, w) in c.iter() {
                    all.add(stack, w);
                }
            }
        }
        if !all.is_empty() {
            apply_quality(&mut verdict, assess(&all, &cfg.quality), &cfg.quality);
        }
    }
    if let Some(g) = git {
        match git_diff(g) {
            Ok(text) => attach_files(&mut verdict.culprits, &parse_unified_diff(&text)),
            Err(e) => notes.push(format!("changed-file mapping skipped: {e}")),
        }
    }
    // Allocation limits found during collection belong in the verdict itself, so a reader of
    // the report sees why the allocation metric is missing or partial.
    if let Some(meta) = store::read_meta(head) {
        verdict.notes.extend(
            meta.warnings
                .into_iter()
                .filter(|w| w.starts_with(crate::alloc_support::NOTE_PREFIX)),
        );
    }
    fs::create_dir_all(out).map_err(|e| io_error("create", out, &e))?;
    let vpath = out.join("verdict.json");
    fs::write(&vpath, report::json(&verdict)).map_err(|e| io_error("write", &vpath, &e))?;
    let inputs = Inputs {
        base: abs(base),
        head: abs(head),
        baseline_mode,
    };
    let ipath = out.join("inputs.json");
    fs::write(
        &ipath,
        serde_json::to_string_pretty(&inputs).unwrap_or_default(),
    )
    .map_err(|e| io_error("write", &ipath, &e))?;
    Ok((verdict, notes))
}

fn abs(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn git_diff(g: &GitRange) -> Result<String, String> {
    let range = format!("{}..{}", g.base, g.head);
    let out = Command::new("git")
        .args(["diff", "-U0", &range])
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`git diff {range}` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Output formats of `report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `report.md`
    Markdown,
    /// `verdict.json`
    Json,
    /// `report.sarif`
    Sarif,
    /// `diff.svg`
    Svg,
}

impl Format {
    /// Parses a comma-separated list such as `md,svg`.
    pub fn parse_list(s: &str) -> Result<Vec<Format>, CliError> {
        s.split(',')
            .map(|p| match p.trim() {
                "md" | "markdown" => Ok(Self::Markdown),
                "json" => Ok(Self::Json),
                "sarif" => Ok(Self::Sarif),
                "svg" => Ok(Self::Svg),
                other => Err(CliError::Usage(format!(
                    "unknown report format `{other}`; expected md, json, sarif or svg"
                ))),
            })
            .collect()
    }
}

/// Reads `verdict.json` and `inputs.json` from `dir`, renders the requested formats into
/// `dir` and returns the files written.
pub fn render(
    dir: &Path,
    formats: &[Format],
    image_url: Option<&str>,
) -> Result<(Verdict, Vec<PathBuf>), CliError> {
    let vpath = dir.join("verdict.json");
    let text = fs::read_to_string(&vpath).map_err(|_| {
        CliError::Usage(format!(
            "{} not found; run `blamegraph compare` or `blamegraph gate` first",
            vpath.display()
        ))
    })?;
    let verdict: Verdict = serde_json::from_str(&text)
        .map_err(|e| CliError::Usage(format!("{}: {e}", vpath.display())))?;
    let mut written = Vec::new();
    let mut put = |name: &str, content: &[u8]| -> Result<(), CliError> {
        let p = dir.join(name);
        fs::write(&p, content).map_err(|e| io_error("write", &p, &e))?;
        written.push(p);
        Ok(())
    };
    for f in formats {
        match f {
            Format::Markdown => put(
                "report.md",
                report::markdown(&verdict, 20, image_url).as_bytes(),
            )?,
            Format::Json => put("verdict.json", report::json(&verdict).as_bytes())?,
            Format::Sarif => put("report.sarif", report::sarif(&verdict).as_bytes())?,
            Format::Svg => {
                let ipath = dir.join("inputs.json");
                let itext = fs::read_to_string(&ipath).map_err(|e| io_error("read", &ipath, &e))?;
                let inputs: Inputs = serde_json::from_str(&itext)
                    .map_err(|e| CliError::Usage(format!("{}: {e}", ipath.display())))?;
                let b = store::read_side(&inputs.base, Side::Base, inputs.baseline_mode)?;
                let h = store::read_side(&inputs.head, Side::Head, false)?;
                if let Some(svg) = svgdiff::render(
                    &b,
                    &h,
                    "blamegraph: base vs head (red = more samples in head)",
                )? {
                    put("diff.svg", &svg)?;
                }
            }
        }
    }
    Ok((verdict, written))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_format_lists() {
        assert_eq!(
            Format::parse_list("md,svg").unwrap(),
            [Format::Markdown, Format::Svg]
        );
        assert!(Format::parse_list("pdf").is_err());
    }

    #[test]
    fn render_without_verdict_is_a_usage_error() {
        let t = tempfile::tempdir().unwrap();
        let e = render(t.path(), &[Format::Markdown], None).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }
}
