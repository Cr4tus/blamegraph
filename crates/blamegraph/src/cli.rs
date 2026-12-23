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
    /// Print a completion script for a shell, for example `blamegraph completions bash`.
    Completions(CompletionsArgs),
}

/// Options for `completions`.
#[derive(Debug, Args)]
pub struct CompletionsArgs {
    /// Shell to generate the script for.
    #[arg(value_enum)]
    pub shell: clap_complete::Shell,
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
    #[arg(long, value_name = "CMD", conflicts_with = "base_ref")]
    pub base: Option<String>,
    /// Command of the head version. Without it, build `--head-ref` instead (see `--build`).
    #[arg(
        long,
        value_name = "CMD",
        conflicts_with_all = ["base_ref", "head_ref", "build", "bin", "prog_args", "trailing"]
    )]
    pub head: Option<String>,
    /// Compare against a stored result directory instead of running base.
    #[arg(
        long,
        value_name = "DIR",
        conflicts_with_all = ["base", "base_ref"]
    )]
    pub baseline: Option<PathBuf>,
    /// Build and profile git refs instead of running commands.
    #[command(flatten)]
    pub refs: RefArgs,
    /// Runs per version (default 10, or `run.runs` from the config).
    #[arg(long, short = 'n')]
    pub runs: Option<usize>,
    /// Unrecorded warm-up runs per version.
    #[arg(long)]
    pub warmup: Option<usize>,
    /// Metrics to collect, comma separated: cpu, alloc, lock, latency.
    #[arg(long, value_delimiter = ',')]
    pub metrics: Option<Vec<String>>,
    /// Path to libblamegraph_shim.so, needed for the alloc metric. Also read from the
    /// BLAMEGRAPH_SHIM environment variable (an empty value counts as not set).
    #[arg(long, value_name = "PATH")]
    pub shim: Option<PathBuf>,
    /// Allocation profile that the command writes on every run (pprof or the shim's text
    /// format), used for the alloc metric instead of the shim. For programs the shim cannot
    /// see, such as Go. Also read from BLAMEGRAPH_ALLOC_PROFILE.
    #[arg(long, value_name = "FILE")]
    pub alloc_profile: Option<PathBuf>,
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

/// Options for building two git refs and profiling the result.
///
/// The refs are checked out into temporary worktrees, built with `--build` and the executable
/// at `--bin` is profiled. Every option can also be set in the `[build]` table of the
/// configuration file; flags win.
#[derive(Debug, Args, Default)]
pub struct RefArgs {
    /// Base revision (branch, tag or commit), for example `origin/main`.
    #[arg(long, value_name = "REV")]
    pub base_ref: Option<String>,
    /// Head revision (default `HEAD`).
    #[arg(long, value_name = "REV")]
    pub head_ref: Option<String>,
    /// Shell command that builds the program, run in each checkout.
    #[arg(long, value_name = "CMD")]
    pub build: Option<String>,
    /// Built executable, relative to the work directory, for example `target/release/app`.
    #[arg(long, value_name = "PATH")]
    pub bin: Option<String>,
    /// Program arguments as one string, split like a shell would. Alternative to `-- ARGS`.
    #[arg(long = "args", value_name = "STRING", allow_hyphen_values = true)]
    pub prog_args: Option<String>,
    /// Environment variable for the build and the program; repeatable.
    #[arg(long = "env", value_name = "KEY=VALUE")]
    pub env: Vec<String>,
    /// Directory inside the repository to build and run in (default: repository root).
    #[arg(long, value_name = "DIR")]
    pub workdir: Option<PathBuf>,
    /// Keep built binaries here between runs; offered to the build as BLAMEGRAPH_CACHE_DIR.
    #[arg(long, value_name = "DIR")]
    pub cache_dir: Option<PathBuf>,
    /// Build time limit in seconds (default 1800).
    #[arg(long, value_name = "SECS")]
    pub build_timeout: Option<u64>,
    /// Program arguments, after `--`.
    #[arg(last = true, value_name = "ARGS")]
    pub trailing: Vec<String>,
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
    fn parses_ref_flow() {
        let c = Cli::try_parse_from([
            "blamegraph",
            "gate",
            "--base-ref",
            "origin/main",
            "--build",
            "make",
            "--bin",
            "out/app",
            "--env",
            "A=1",
            "--",
            "--bench",
            "5",
        ])
        .unwrap();
        let Command::Gate(g) = c.command else {
            panic!("not gate")
        };
        assert!(g.run.head.is_none());
        assert_eq!(g.run.refs.base_ref.as_deref(), Some("origin/main"));
        assert_eq!(g.run.refs.trailing, ["--bench", "5"]);
        assert_eq!(g.run.refs.env, ["A=1"]);
    }

    #[test]
    fn ref_flow_conflicts_with_commands() {
        for extra in [
            ["--base-ref", "x", "--base", "y"],
            ["--base-ref", "x", "--baseline", "d"],
        ] {
            let mut v = vec!["blamegraph", "gate", "--head", "h"];
            v.extend(extra);
            assert!(Cli::try_parse_from(v).is_err());
        }
        assert!(
            Cli::try_parse_from(["blamegraph", "gate", "--head", "h", "--build", "make"]).is_err()
        );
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
