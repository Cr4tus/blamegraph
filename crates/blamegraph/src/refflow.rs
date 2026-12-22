//! The "build two git refs, then compare" flow: merges flags with the `[build]` table, checks
//! out and builds both refs in temporary worktrees and produces the commands to profile.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use blamegraph_core::config::BuildConfig;

use crate::build::{BuildSpec, build_side};
use crate::cli::RunArgs;
use crate::collect::split_command;
use crate::error::CliError;
use crate::pipeline::GitRange;
use crate::refs::{Repo, Worktrees};

/// The flow is used when no `--head` command is given.
pub fn is_ref_mode(a: &RunArgs) -> bool {
    a.head.is_none()
}

/// Everything needed to build and launch, after merging flags and configuration.
#[derive(Debug)]
pub struct Inputs {
    /// Base revision, absent in baseline mode.
    pub base_ref: Option<String>,
    /// Head revision.
    pub head_ref: String,
    /// How to build.
    pub spec: BuildSpec,
    /// Program arguments.
    pub args: Vec<String>,
    /// Environment of the profiled program (the build gets it too).
    pub env: BTreeMap<String, String>,
    /// Work directory relative to the repository root (empty for the root).
    pub workdir: PathBuf,
}

fn parse_env(items: &[String]) -> Result<BTreeMap<String, String>, CliError> {
    let mut m = BTreeMap::new();
    for i in items {
        match i.split_once('=') {
            Some((k, v)) if !k.is_empty() => {
                m.insert(k.to_owned(), v.to_owned());
            }
            _ => {
                return Err(CliError::Usage(format!(
                    "--env expects KEY=VALUE, got `{i}`"
                )));
            }
        }
    }
    Ok(m)
}

/// Merges command-line flags over the `[build]` table and validates the result.
///
/// `has_baseline` says that a stored baseline is available, which makes `--base-ref`
/// optional; `need_base` is false for commands that only run head.
pub fn resolve_inputs(
    a: &RunArgs,
    cfg: &BuildConfig,
    has_baseline: bool,
    need_base: bool,
) -> Result<Inputs, CliError> {
    if a.base.is_some() {
        return Err(CliError::Usage(
            "--base is a command; with --head-ref use --base-ref, or pass both --base and \
             --head as commands"
                .into(),
        ));
    }
    let r = &a.refs;
    let mut merged = cfg.clone();
    if let Some(v) = &r.build {
        merged.command = Some(v.clone());
    }
    if let Some(v) = &r.bin {
        merged.bin = Some(v.clone());
    }
    if let Some(v) = &r.workdir {
        merged.workdir = Some(v.to_string_lossy().into_owned());
    }
    if let Some(v) = &r.cache_dir {
        merged.cache_dir = Some(v.to_string_lossy().into_owned());
    }
    if let Some(v) = r.build_timeout {
        merged.timeout_secs = v;
    }
    if let Some(v) = &r.base_ref {
        merged.base_ref = Some(v.clone());
    } else if a.baseline.is_some() {
        merged.base_ref = None;
    }
    if let Some(v) = &r.head_ref {
        merged.head_ref = Some(v.clone());
    }
    merged.env.extend(parse_env(&r.env)?);
    if !r.trailing.is_empty() && r.prog_args.is_some() {
        return Err(CliError::Usage(
            "give program arguments either after `--` or with --args, not both".into(),
        ));
    }
    if !r.trailing.is_empty() {
        merged.args = r.trailing.clone();
    } else if let Some(s) = &r.prog_args {
        merged.args = split_command_allow_empty(s)?;
    }
    merged.validate()?;

    let command = merged.command.clone().ok_or_else(|| {
        CliError::Usage(
            "to compare git refs give the build recipe: --build <CMD> (or build.command in \
             blamegraph.toml). To compare two ready-made commands use --base and --head."
                .into(),
        )
    })?;
    let bin = merged.bin.clone().ok_or_else(|| {
        CliError::Usage(
            "to compare git refs give the built executable: --bin <PATH> (or build.bin in \
             blamegraph.toml), relative to the work directory"
                .into(),
        )
    })?;
    if merged.base_ref.is_none() && need_base && !has_baseline {
        return Err(CliError::Usage(
            "give --base-ref <REV> (for example origin/main) or --baseline <DIR> to say what \
             to compare against"
                .into(),
        ));
    }
    let cache_dir = merged
        .cache_dir
        .as_deref()
        .map(|c| std::path::absolute(c).unwrap_or_else(|_| PathBuf::from(c)));
    Ok(Inputs {
        base_ref: merged.base_ref,
        head_ref: merged.head_ref.unwrap_or_else(|| "HEAD".to_owned()),
        spec: BuildSpec {
            command,
            bin,
            env: merged.env.clone(),
            timeout: Duration::from_secs(merged.timeout_secs),
            cache_dir,
        },
        args: merged.args,
        env: merged.env,
        workdir: merged.workdir.map(PathBuf::from).unwrap_or_default(),
    })
}

fn split_command_allow_empty(s: &str) -> Result<Vec<String>, CliError> {
    if s.trim().is_empty() {
        Ok(Vec::new())
    } else {
        split_command(s)
    }
}

/// Command line that starts `bin` in `dir` with `env` and `args`. A tiny `sh` wrapper that
/// `exec`s the program, so profilers see the program and not the shell.
pub fn launch_command(
    dir: &Path,
    env: &BTreeMap<String, String>,
    bin: &Path,
    args: &[String],
) -> Vec<String> {
    let mut v: Vec<String> = [
        "sh",
        "-c",
        "cd \"$1\" || exit 127; shift; exec \"$@\"",
        "blamegraph-launch",
    ]
    .map(String::from)
    .into();
    v.push(dir.to_string_lossy().into_owned());
    if !env.is_empty() {
        v.push("env".into());
        v.extend(env.iter().map(|(k, val)| format!("{k}={val}")));
    }
    v.push(bin.to_string_lossy().into_owned());
    v.extend(args.iter().cloned());
    v
}

/// Built refs, ready to profile. Dropping it removes the worktrees.
pub struct Resolved {
    /// Command of the base side; `None` in baseline mode.
    pub base: Option<Vec<String>>,
    /// Command of the head side.
    pub head: Vec<String>,
    /// The two commits, for mapping culprits to changed files.
    pub git: Option<GitRange>,
    guard: Worktrees,
}

impl Resolved {
    /// Removes the temporary worktrees and returns the commit range.
    pub fn finish(self) -> Option<GitRange> {
        let Self { git, guard, .. } = self;
        drop(guard);
        git
    }
}

/// Resolves both refs, checks them out, builds them and returns the commands to profile.
pub fn prepare(
    inp: &Inputs,
    start: &Path,
    progress: &mut dyn FnMut(&str),
) -> Result<Resolved, CliError> {
    let repo = Repo::discover(start)?;
    let head_sha = repo.resolve(&inp.head_ref)?;
    let base_sha = inp
        .base_ref
        .as_deref()
        .map(|r| repo.resolve(r))
        .transpose()?;
    if base_sha.as_deref() == Some(head_sha.as_str()) {
        progress("warning: base and head are the same commit; expect no difference");
    }
    let wt = Worktrees::create(&repo)?;
    let stage = wt.root().join("stage");
    let mut side = |name: &str, rev: &str, sha: &str| -> Result<Vec<String>, CliError> {
        progress(&format!(
            "checking out {name} {rev} ({})",
            &sha[..sha.len().min(12)]
        ));
        let tree = wt.add(&format!("wt-{name}"), sha)?;
        let workdir = tree.join(&inp.workdir);
        if !workdir.is_dir() {
            return Err(CliError::Usage(format!(
                "the work directory `{}` does not exist at {name} {rev}",
                inp.workdir.display()
            )));
        }
        progress(&format!("building {name}: {}", inp.spec.command));
        let t = std::time::Instant::now();
        let b = build_side(&inp.spec, name, sha, &workdir, &stage)?;
        progress(&if b.cached {
            format!("{name}: reused cached binary")
        } else {
            format!("{name}: built in {:.1}s", t.elapsed().as_secs_f64())
        });
        Ok(launch_command(&workdir, &inp.env, &b.bin, &inp.args))
    };
    let base = match (&inp.base_ref, &base_sha) {
        (Some(r), Some(s)) => Some(side("base", r, s)?),
        _ => None,
    };
    let head = side("head", &inp.head_ref, &head_sha)?;
    let git = base_sha.map(|b| GitRange {
        base: b,
        head: head_sha,
    });
    Ok(Resolved {
        base,
        head,
        git,
        guard: wt,
    })
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::cli::{Cli, Command};
    use crate::refs::testrepo::{git as tgit, repo_with_commits};

    fn args(extra: &[&str]) -> RunArgs {
        let mut v = vec!["blamegraph", "gate"];
        v.extend(extra);
        let Command::Gate(g) = Cli::try_parse_from(v).unwrap().command else {
            panic!()
        };
        g.run
    }

    fn base_cfg() -> BuildConfig {
        BuildConfig::default()
    }

    #[test]
    fn flags_override_config_and_head_defaults_to_head() {
        let mut cfg = base_cfg();
        cfg.command = Some("make".into());
        cfg.bin = Some("old".into());
        cfg.args = vec!["x".into()];
        cfg.env.insert("A".into(), "cfg".into());
        cfg.env.insert("B".into(), "cfg".into());
        let a = args(&[
            "--base-ref",
            "main",
            "--bin",
            "new",
            "--env",
            "A=cli",
            "--",
            "-n",
            "3",
        ]);
        let i = resolve_inputs(&a, &cfg, false, true).unwrap();
        assert_eq!(i.spec.command, "make");
        assert_eq!(i.spec.bin, "new");
        assert_eq!(i.head_ref, "HEAD");
        assert_eq!(i.base_ref.as_deref(), Some("main"));
        assert_eq!(i.args, ["-n", "3"]);
        assert_eq!(i.env["A"], "cli");
        assert_eq!(i.env["B"], "cfg");
        assert_eq!(i.spec.timeout, Duration::from_secs(1800));
    }

    #[test]
    fn config_alone_is_enough_and_args_string_is_split() {
        let mut cfg = base_cfg();
        cfg.command = Some("make".into());
        cfg.bin = Some("app".into());
        cfg.base_ref = Some("origin/main".into());
        cfg.workdir = Some("svc".into());
        let a = args(&["--args", "--name 'a b' 5"]);
        let i = resolve_inputs(&a, &cfg, false, true).unwrap();
        assert_eq!(i.args, ["--name", "a b", "5"]);
        assert_eq!(i.workdir, PathBuf::from("svc"));
        assert_eq!(i.base_ref.as_deref(), Some("origin/main"));
    }

    #[test]
    fn missing_pieces_are_usage_errors() {
        let cfg = base_cfg();
        let e = resolve_inputs(&args(&["--base-ref", "m"]), &cfg, false, true).unwrap_err();
        assert!(e.to_string().contains("--build"), "{e}");
        let e = resolve_inputs(
            &args(&["--base-ref", "m", "--build", "x"]),
            &cfg,
            false,
            true,
        )
        .unwrap_err();
        assert!(e.to_string().contains("--bin"), "{e}");
        let e =
            resolve_inputs(&args(&["--build", "x", "--bin", "y"]), &cfg, false, true).unwrap_err();
        assert!(e.to_string().contains("--base-ref"), "{e}");
        // A baseline, or a command that only runs head, makes the base optional.
        assert!(resolve_inputs(&args(&["--build", "x", "--bin", "y"]), &cfg, true, true).is_ok());
        assert!(resolve_inputs(&args(&["--build", "x", "--bin", "y"]), &cfg, false, false).is_ok());
    }

    #[test]
    fn bad_values_are_rejected() {
        let cfg = base_cfg();
        let ok = ["--base-ref", "m", "--build", "x", "--bin", "y"];
        let with = |extra: &[&str]| {
            let mut v = ok.to_vec();
            v.extend(extra);
            resolve_inputs(&args(&v), &cfg, false, true)
        };
        assert!(with(&["--env", "NOEQUALS"]).is_err());
        assert!(with(&["--env", "=v"]).is_err());
        assert!(with(&["--workdir", "../x"]).is_err());
        assert!(with(&["--workdir", "/abs"]).is_err());
        assert!(with(&["--build-timeout", "0"]).is_err());
        assert!(with(&["--args", "a", "--", "b"]).is_err());
        assert!(with(&["--args", "'unterminated"]).is_err());
    }

    #[test]
    fn cli_baseline_beats_configured_base_ref() {
        let mut cfg = base_cfg();
        cfg.base_ref = Some("main".into());
        let a = args(&["--build", "x", "--bin", "y", "--baseline", "dir"]);
        let i = resolve_inputs(&a, &cfg, true, true).unwrap();
        assert!(i.base_ref.is_none());
    }

    #[test]
    fn launch_command_shape() {
        let mut env = BTreeMap::new();
        env.insert("K".to_owned(), "v w".to_owned());
        let c = launch_command(Path::new("/w"), &env, Path::new("/b/app"), &["1".into()]);
        assert_eq!(&c[..2], ["sh", "-c"]);
        assert_eq!(&c[4..], ["/w", "env", "K=v w", "/b/app", "1"]);
        let c = launch_command(Path::new("/w"), &BTreeMap::new(), Path::new("/b/app"), &[]);
        assert_eq!(&c[4..], ["/w", "/b/app"]);
    }

    #[test]
    fn launched_program_runs_in_the_workdir_with_env() {
        let d = tempfile::tempdir().unwrap();
        let mut env = BTreeMap::new();
        env.insert("MARK".to_owned(), "seen".to_owned());
        let c = launch_command(
            d.path(),
            &env,
            Path::new("/bin/sh"),
            &["-c".into(), "echo $MARK; pwd -P".into()],
        );
        let out = std::process::Command::new(&c[0])
            .args(&c[1..])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let want = std::fs::canonicalize(d.path()).unwrap();
        assert_eq!(text, format!("seen\n{}\n", want.display()));
    }

    fn inputs(base: Option<&str>, command: &str) -> Inputs {
        Inputs {
            base_ref: base.map(String::from),
            head_ref: "HEAD".into(),
            spec: BuildSpec {
                command: command.into(),
                bin: "app".into(),
                env: BTreeMap::new(),
                timeout: Duration::from_secs(30),
                cache_dir: None,
            },
            args: vec![],
            env: BTreeMap::new(),
            workdir: PathBuf::new(),
        }
    }

    #[test]
    fn prepare_builds_both_sides_and_cleans_up() {
        let t = repo_with_commits(2);
        let before = tgit(t.path(), &["status", "--porcelain"]);
        let inp = inputs(Some("HEAD~1"), "cp file.txt app");
        let r = prepare(&inp, t.path(), &mut |_| {}).unwrap();
        let (b, h) = (r.base.clone().unwrap(), r.head.clone());
        let b_bin = PathBuf::from(&b[5]);
        // The staged binaries hold each side's content: file.txt of commit 1 and commit 2.
        assert_eq!(std::fs::read_to_string(&b_bin).unwrap(), "1\n");
        assert_eq!(std::fs::read_to_string(&h[5]).unwrap(), "2\n");
        let root = b_bin.ancestors().find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("blamegraph-wt-"))
        });
        let root = root.unwrap().to_path_buf();
        let git = r.finish().unwrap();
        assert_eq!(git.base, tgit(t.path(), &["rev-parse", "HEAD~1"]));
        assert_eq!(git.head, tgit(t.path(), &["rev-parse", "HEAD"]));
        assert!(!root.exists());
        assert_eq!(tgit(t.path(), &["worktree", "list"]).lines().count(), 1);
        assert_eq!(tgit(t.path(), &["status", "--porcelain"]), before);
    }

    #[test]
    fn failed_build_cleans_up_and_names_the_side() {
        let t = repo_with_commits(2);
        let inp = inputs(Some("HEAD~1"), "echo broken >&2; exit 1");
        let e = prepare(&inp, t.path(), &mut |_| {}).err().unwrap();
        assert!(e.to_string().contains("base build"), "{e}");
        assert!(e.to_string().contains("broken"), "{e}");
        assert_eq!(tgit(t.path(), &["worktree", "list"]).lines().count(), 1);
    }

    #[test]
    fn head_build_failure_after_base_success_cleans_up() {
        let t = repo_with_commits(2);
        // Fails only at the head commit, where file.txt contains 2.
        let inp = inputs(Some("HEAD~1"), "grep -q 1 file.txt && cp file.txt app");
        let e = prepare(&inp, t.path(), &mut |_| {}).err().unwrap();
        assert!(e.to_string().contains("head build"), "{e}");
        assert_eq!(tgit(t.path(), &["worktree", "list"]).lines().count(), 1);
    }

    #[test]
    fn baseline_mode_builds_head_only() {
        let t = repo_with_commits(1);
        let r = prepare(&inputs(None, "cp file.txt app"), t.path(), &mut |_| {}).unwrap();
        assert!(r.base.is_none());
        assert!(r.finish().is_none());
    }

    #[test]
    fn unknown_ref_fails_before_any_worktree() {
        let t = repo_with_commits(1);
        let e = prepare(&inputs(Some("nope"), "true"), t.path(), &mut |_| {})
            .err()
            .unwrap();
        assert_eq!(e.exit_code(), 2);
        assert_eq!(tgit(t.path(), &["worktree", "list"]).lines().count(), 1);
    }

    #[test]
    fn workdir_inside_the_repository() {
        let t = repo_with_commits(1);
        std::fs::create_dir(t.path().join("svc")).unwrap();
        std::fs::write(t.path().join("svc/x.txt"), "z").unwrap();
        tgit(t.path(), &["add", "svc/x.txt"]);
        tgit(t.path(), &["commit", "-q", "-m", "svc"]);
        let mut inp = inputs(Some("HEAD~1"), "cp x.txt app");
        inp.workdir = PathBuf::from("svc");
        // svc does not exist at HEAD~1.
        let e = prepare(&inp, t.path(), &mut |_| {}).err().unwrap();
        assert!(e.to_string().contains("work directory"), "{e}");
        inp.base_ref = Some("HEAD".into());
        let r = prepare(&inp, t.path(), &mut |_| {}).unwrap();
        r.finish();
    }
}
