//! Command implementations.

use std::path::{Path, PathBuf};

use blamegraph_core::config::Config;

use crate::cli::{
    AnalysisArgs, Cli, Command, CompareArgs, CompletionsArgs, DoctorArgs, GateArgs, ReportArgs,
    RunArgs,
};
use crate::collect::{Collector, split_command};
use crate::error::{CliError, EXIT_PASS, io_error, status_exit};
use crate::output::{use_color, verdict_text};
use crate::pipeline::{self, Format, GitRange};
use crate::refflow::{self, Resolved};
use crate::runner::{self, Plan};

fn load_config(path: Option<&Path>) -> Result<Config, CliError> {
    let (path, explicit) = match path {
        Some(p) => (p.to_path_buf(), true),
        None => (PathBuf::from("blamegraph.toml"), false),
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => Config::from_toml(&text)
            .map_err(|e| CliError::Usage(format!("{}: {e}", path.display()))),
        Err(e) if !explicit && e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(io_error("read config", &path, &e)),
    }
}

fn apply_analysis(cfg: &mut Config, a: &AnalysisArgs) -> Result<(), CliError> {
    if let Some(f) = a.fdr {
        cfg.stats.fdr = f;
    }
    if let Some(s) = a.seed {
        cfg.stats.seed = s;
    }
    Ok(cfg.validate()?)
}

fn apply_run(cfg: &mut Config, a: &RunArgs) -> Result<(), CliError> {
    if let Some(n) = a.runs {
        cfg.run.runs = n;
    }
    if let Some(n) = a.warmup {
        cfg.run.warmup = n;
    }
    if let Some(m) = &a.metrics {
        cfg.run.metrics = m.clone();
    }
    Ok(cfg.validate()?)
}

fn git_range(a: &AnalysisArgs) -> Option<GitRange> {
    match (&a.git_base, &a.git_head) {
        (Some(b), Some(h)) => Some(GitRange {
            base: b.clone(),
            head: h.clone(),
        }),
        _ => None,
    }
}

/// Runs a command and returns the process exit code.
pub fn dispatch(command: Command, json: bool, collector: &dyn Collector) -> Result<i32, CliError> {
    match command {
        Command::Run(a) => run(&a, json, collector).map(|()| EXIT_PASS),
        Command::Compare(a) => compare(&a, json),
        Command::Report(a) => report(&a, json),
        Command::Gate(a) => gate(&a, json, collector),
        Command::Doctor(a) => Ok(doctor(&a, json)),
        Command::Completions(a) => Ok(completions(&a)),
    }
}

/// Writes the completion script of a shell to standard output.
fn completions(a: &CompletionsArgs) -> i32 {
    let mut cmd = <Cli as clap::CommandFactory>::command();
    clap_complete::generate(a.shell, &mut cmd, "blamegraph", &mut std::io::stdout());
    EXIT_PASS
}

fn doctor(a: &DoctorArgs, json: bool) -> i32 {
    let checks = crate::doctor::run(a.binary.as_deref());
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&checks).unwrap_or_default()
        );
    } else {
        print!("{}", crate::doctor::render(&checks));
    }
    crate::doctor::exit_code(&checks)
}

/// The stored baseline to compare against: `--baseline`, or `baseline.path` from the config
/// when no `--base` command is given.
fn effective_baseline(a: &RunArgs, cfg: &Config) -> Option<PathBuf> {
    match (&a.base, &a.baseline) {
        (None, Some(p)) => Some(p.clone()),
        (None, None) => cfg.baseline.path.as_ref().map(PathBuf::from),
        _ => None,
    }
}

/// Builds the refs when the ref flow is in use; `None` when commands were given.
fn prepare_refs(a: &RunArgs, cfg: &Config, need_base: bool) -> Result<Option<Resolved>, CliError> {
    if !refflow::is_ref_mode(a) {
        return Ok(None);
    }
    let has_baseline = effective_baseline(a, cfg).is_some();
    let inputs = refflow::resolve_inputs(a, &cfg.build, has_baseline, need_base)?;
    let cwd = std::env::current_dir().map_err(|e| CliError::Env(format!("current dir: {e}")))?;
    let resolved = refflow::prepare(&inputs, &cwd, &mut |m| eprintln!("blamegraph: {m}"))?;
    Ok(Some(resolved))
}

fn plan_for<'a>(
    a: &RunArgs,
    cfg: &'a Config,
    resolved: Option<&Resolved>,
    need_base: bool,
) -> Result<Plan<'a>, CliError> {
    let (base, head) = if let Some(r) = resolved {
        (r.base.clone(), r.head.clone())
    } else {
        let head = a.head.as_deref().ok_or_else(|| {
            CliError::Usage("give --head <CMD>, or --head-ref with --build and --bin".into())
        })?;
        let base = match (&a.base, effective_baseline(a, cfg)) {
            (Some(b), _) => Some(split_command(b)?),
            (None, Some(_)) => None,
            (None, None) if !need_base => None,
            (None, None) => {
                return Err(CliError::Usage(
                    "give --base <CMD> or --baseline <DIR> (or baseline.path in the config) to \
                     say what to compare against"
                        .into(),
                ));
            }
        };
        (base, split_command(head)?)
    };
    let shim = if cfg.wants("alloc") {
        runner::find_shim(a.shim.as_deref())
    } else {
        None
    };
    Ok(Plan {
        base,
        head,
        cfg,
        out: a.out.clone(),
        shim,
        alloc_profile: a
            .alloc_profile
            .clone()
            .or_else(|| crate::runner::env_path("BLAMEGRAPH_ALLOC_PROFILE")),
    })
}

fn run(a: &RunArgs, json: bool, collector: &dyn Collector) -> Result<(), CliError> {
    let mut cfg = load_config(a.config.as_deref())?;
    apply_run(&mut cfg, a)?;
    let resolved = prepare_refs(a, &cfg, false)?;
    // With commands, `run` keeps requiring a base; with refs, `--head-ref` alone records a
    // baseline.
    let plan = plan_for(a, &cfg, resolved.as_ref(), !refflow::is_ref_mode(a))?;
    let meta = runner::execute(collector, &plan, &mut |m| eprintln!("blamegraph: {m}"));
    drop(resolved);
    let meta = meta?;
    for w in &meta.warnings {
        eprintln!("blamegraph: warning: {w}");
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&meta).unwrap_or_default()
        );
    } else {
        println!(
            "Saved {} runs per version to {}",
            meta.runs,
            a.out.display()
        );
    }
    Ok(())
}

fn print_verdict(v: &blamegraph_core::analyze::Verdict, notes: &[String], json: bool) {
    for n in notes {
        eprintln!("blamegraph: warning: {n}");
    }
    if json {
        println!("{}", blamegraph_core::report::json(v));
    } else {
        print!("{}", verdict_text(v, use_color()));
    }
}

fn compare(a: &CompareArgs, json: bool) -> Result<i32, CliError> {
    let mut cfg = load_config(a.config.as_deref())?;
    apply_analysis(&mut cfg, &a.analysis)?;
    let (v, notes) = pipeline::compare(
        &a.base,
        &a.head,
        a.baseline,
        &cfg,
        git_range(&a.analysis).as_ref(),
        &a.out,
    )?;
    print_verdict(&v, &notes, json);
    Ok(status_exit(v.status))
}

fn parse_formats(list: &[String]) -> Result<Vec<Format>, CliError> {
    Format::parse_list(&list.join(","))
}

fn report(a: &ReportArgs, json: bool) -> Result<i32, CliError> {
    let formats = parse_formats(&a.formats)?;
    let (v, files) = pipeline::render(&a.dir, &formats, a.image_url.as_deref())?;
    if json {
        println!("{}", blamegraph_core::report::json(&v));
    } else {
        for f in files {
            println!("wrote {}", f.display());
        }
    }
    Ok(EXIT_PASS)
}

fn gate(a: &GateArgs, json: bool, collector: &dyn Collector) -> Result<i32, CliError> {
    let mut cfg = load_config(a.run.config.as_deref())?;
    apply_run(&mut cfg, &a.run)?;
    apply_analysis(&mut cfg, &a.analysis)?;
    let resolved = prepare_refs(&a.run, &cfg, true)?;
    let plan = plan_for(&a.run, &cfg, resolved.as_ref(), true)?;
    let meta = runner::execute(collector, &plan, &mut |m| eprintln!("blamegraph: {m}"));
    // The worktrees are not needed for the comparison: free them before the statistics.
    let ref_range = resolved.and_then(Resolved::finish);
    let meta = meta?;
    let mut notes = meta.warnings.clone();
    let (base_dir, baseline_mode) = match effective_baseline(&a.run, &cfg) {
        Some(b) => (b, true),
        None => (a.run.out.clone(), false),
    };
    let (v, n) = pipeline::compare(
        &base_dir,
        &a.run.out,
        baseline_mode,
        &cfg,
        git_range(&a.analysis).or(ref_range).as_ref(),
        &a.run.out,
    )?;
    notes.extend(n);
    let formats = [Format::Markdown, Format::Sarif, Format::Svg];
    pipeline::render(&a.run.out, &formats, a.image_url.as_deref())?;
    print_verdict(&v, &notes, json);
    Ok(status_exit(v.status))
}
