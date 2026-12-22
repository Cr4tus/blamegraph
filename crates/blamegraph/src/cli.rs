//! Command-line definition.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

const AFTER_HELP: &str = "\
Exit codes:
  0  no regression
  1  confirmed regression
  2  usage or configuration error
  3  environment error (perf missing, permissions, empty profile)
  4  inconclusive: too few runs or too much noise to decide

Colour is disabled when NO_COLOR is set or output is not a terminal.";

/// Profiles two versions of a program and tells you which functions genuinely regressed.
#[derive(Debug, Parser)]
#[command(name = "blamegraph", version, about, long_about = None, after_help = AFTER_HELP)]
pub struct Cli {
    /// Print machine-readable JSON instead of text where a command prints a result.
    #[arg(long, global = true)]
    pub json: bool,
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// Subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Execute base and head in interleaved order and save the profiles.
    Run(RunArgs),
    /// Compare two saved result directories and write the verdict.
    Compare(CompareArgs),
    /// Render a saved verdict as Markdown, SARIF, JSON and a differential flamegraph.
    Report(ReportArgs),
    /// run + compare + report; the exit code tells CI what to do.
    Gate(GateArgs),
    /// Check that perf, its events and a binary can produce usable profiles, and say how to fix
    /// what cannot.
    Doctor(DoctorArgs),
}

/// Options for `doctor`.
#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Program to inspect for symbols, debug info and frame pointers.
    #[arg(long, value_name = "PATH")]
    pub binary: Option<PathBuf>,
}

/// Options shared by `run` and `gate`.
#[derive(Debug, Args)]
pub struct RunArgs {
    /// Command of the base version, for example `./target-base/app --bench`.
    #[arg(long, value_name = "CMD")]
    pub base: Option<String>,
    /// Command of the head version.
    #[arg(long, value_name = "CMD")]
    pub head: String,
    /// Compare against a stored result directory instead of running base.
    #[arg(long, value_name = "DIR", conflicts_with = "base")]
    pub baseline: Option<PathBuf>,
    /// Runs per version (default 10, or `run.runs` from the config).
    #[arg(long, short = 'n')]
    pub runs: Option<usize>,
    /// Unrecorded warm-up runs per version.
    #[arg(long)]
    pub warmup: Option<usize>,
    /// Metrics to collect, comma separated: cpu, alloc, lock, latency.
    #[arg(long, value_delimiter = ',')]
    pub metrics: Option<Vec<String>>,
    /// Path to libblamegraph_shim.so, needed for the alloc metric.
    #[arg(long, env = "BLAMEGRAPH_SHIM", value_name = "PATH")]
    pub shim: Option<PathBuf>,
    /// Configuration file (default: ./blamegraph.toml if present).
    #[arg(long, short = 'c', value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Result directory.
    #[arg(
        long,
        short = 'o',
        default_value = "blamegraph-out",
        value_name = "DIR"
    )]
    pub out: PathBuf,
}

/// Statistics and mapping options shared by `compare` and `gate`.
#[derive(Debug, Args)]
pub struct AnalysisArgs {
    /// False discovery rate (default 0.05).
    #[arg(long)]
    pub fdr: Option<f64>,
    /// Seed for the bootstrap (default 1).
    #[arg(long)]
    pub seed: Option<u64>,
    /// Git revision of base, to map culprits to changed files (needs --git-head).
    #[arg(long, requires = "git_head")]
    pub git_base: Option<String>,
    /// Git revision of head.
    #[arg(long, requires = "git_base")]
    pub git_head: Option<String>,
}

/// Options for `compare`.
#[derive(Debug, Args)]
pub struct CompareArgs {
    /// Base result directory (a result directory or a directory of run-* folders).
    #[arg(long, value_name = "DIR")]
    pub base: PathBuf,
    /// Head result directory.
    #[arg(long, value_name = "DIR")]
    pub head: PathBuf,
    /// Treat --base as a stored baseline: use its head runs if it has no base runs.
    #[arg(long)]
    pub baseline: bool,
    /// Configuration file.
    #[arg(long, short = 'c', value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Where to write verdict.json.
    #[arg(
        long,
        short = 'o',
        default_value = "blamegraph-out",
        value_name = "DIR"
    )]
    pub out: PathBuf,
    /// Analysis options.
    #[command(flatten)]
    pub analysis: AnalysisArgs,
}

/// Options for `report`.
#[derive(Debug, Args)]
pub struct ReportArgs {
    /// Directory containing verdict.json (the `--out` of compare or gate).
    #[arg(default_value = "blamegraph-out", value_name = "DIR")]
    pub dir: PathBuf,
    /// Formats, comma separated: md, json, sarif, svg.
    #[arg(long, value_delimiter = ',', default_value = "md,sarif,svg")]
    pub formats: Vec<String>,
    /// URL of the published flamegraph, embedded in the Markdown.
    #[arg(long)]
    pub image_url: Option<String>,
}

/// Options for `gate`.
#[derive(Debug, Args)]
pub struct GateArgs {
    /// Run options.
    #[command(flatten)]
    pub run: RunArgs,
    /// Analysis options.
    #[command(flatten)]
    pub analysis: AnalysisArgs,
    /// URL of the published flamegraph, embedded in the Markdown.
    #[arg(long)]
    pub image_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_gate() {
        let c = Cli::try_parse_from([
            "blamegraph",
            "gate",
            "--base",
            "a",
            "--head",
            "b",
            "-n",
            "7",
        ])
        .unwrap();
        let Command::Gate(g) = c.command else {
            panic!("not gate")
        };
        assert_eq!(g.run.runs, Some(7));
        assert_eq!(g.run.base.as_deref(), Some("a"));
    }

    #[test]
    fn base_and_baseline_conflict() {
        assert!(
            Cli::try_parse_from([
                "blamegraph",
                "run",
                "--base",
                "a",
                "--baseline",
                "d",
                "--head",
                "b"
            ])
            .is_err()
        );
    }

    #[test]
    fn git_flags_need_each_other() {
        assert!(
            Cli::try_parse_from([
                "blamegraph",
                "compare",
                "--base",
                "a",
                "--head",
                "b",
                "--git-base",
                "x"
            ])
            .is_err()
        );
    }
}
