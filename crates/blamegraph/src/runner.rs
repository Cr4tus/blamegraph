//! Interleaved execution of base and head.

use std::path::{Path, PathBuf};

use blamegraph_core::config::Config;

use crate::collect::{Collector, Request};
use crate::error::CliError;
use crate::store::{self, Meta, Side};

/// What to run.
pub struct Plan<'a> {
    /// Base command; `None` in baseline mode.
    pub base: Option<Vec<String>>,
    /// Head command.
    pub head: Vec<String>,
    /// Configuration.
    pub cfg: &'a Config,
    /// Result directory.
    pub out: PathBuf,
    /// Allocation shim path.
    pub shim: Option<PathBuf>,
    /// Allocation profile written by the command on each run, used instead of the shim.
    pub alloc_profile: Option<PathBuf>,
}

/// Runs warm-ups, then `runs` iterations in the order base, head, base, head, ... and writes
/// every run to `plan.out`. `progress` receives one line per step.
pub fn execute(
    collector: &dyn Collector,
    plan: &Plan<'_>,
    progress: &mut dyn FnMut(&str),
) -> Result<Meta, CliError> {
    let rc = &plan.cfg.run;
    let mut warnings: Vec<String> = Vec::new();
    for w in 1..=rc.warmup {
        progress(&format!("warm-up {w}/{}", rc.warmup));
        if let Some(b) = &plan.base {
            collector.warm_up(b)?;
        }
        collector.warm_up(&plan.head)?;
    }
    for n in 1..=rc.runs {
        let mut one = |side: Side, cmd: &[String]| -> Result<(), CliError> {
            progress(&format!("run {n}/{} {}", rc.runs, side.dir()));
            let req = Request {
                command: cmd,
                cfg: rc,
                shim: plan.shim.as_deref(),
                alloc_profile: plan.alloc_profile.as_deref(),
            };
            let c = collector.collect(&req)?;
            for w in c.warnings {
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
            store::write_run(
                &plan.out.join(side.dir()).join(store::run_dir_name(n)),
                &c.data,
            )
        };
        if let Some(b) = &plan.base {
            one(Side::Base, b)?;
        }
        one(Side::Head, &plan.head)?;
    }
    let meta = Meta {
        format: 1,
        base_cmd: plan.base.as_ref().map(|c| c.join(" ")),
        head_cmd: plan.head.join(" "),
        runs: rc.runs,
        metrics: rc.metrics.clone(),
        warnings,
    };
    store::write_meta(&plan.out, &meta)?;
    Ok(meta)
}

/// A path from an environment variable. An empty value counts as not set: the GitHub Action
/// exports empty variables for things it has not got, and clap would reject them as a usage error.
pub fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Locates the allocation shim: explicit path, `BLAMEGRAPH_SHIM`, or next to the executable.
pub fn find_shim(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    if let Some(p) = env_path("BLAMEGRAPH_SHIM") {
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("libblamegraph_shim.so"),
        dir.join("../libblamegraph_shim.so"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use blamegraph_core::folded::Folded;
    use blamegraph_core::model::RunData;

    use super::*;
    use crate::collect::Collected;

    /// Records the order of calls and returns canned data.
    struct Fixture {
        calls: RefCell<Vec<String>>,
        fail_on: Option<usize>,
    }

    impl Collector for Fixture {
        fn collect(&self, req: &Request<'_>) -> Result<Collected, CliError> {
            let mut calls = self.calls.borrow_mut();
            calls.push(format!("collect:{}", req.command[0]));
            if self.fail_on == Some(calls.len()) {
                return Err(CliError::Env("perf broke".into()));
            }
            let data = RunData {
                wall_secs: 1.0,
                sample_hz: 100.0,
                cpu: Some(Folded::parse("main;f 10\n").unwrap()),
                ..RunData::default()
            };
            Ok(Collected {
                data,
                warnings: vec!["lock skipped".into()],
            })
        }
        fn warm_up(&self, command: &[String]) -> Result<(), CliError> {
            self.calls.borrow_mut().push(format!("warm:{}", command[0]));
            Ok(())
        }
    }

    fn cfg(runs: usize, warmup: usize) -> Config {
        let mut c = Config::default();
        c.run.runs = runs;
        c.run.warmup = warmup;
        c
    }

    #[test]
    fn interleaves_base_and_head_and_writes_results() {
        let t = tempfile::tempdir().unwrap();
        let cfg = cfg(3, 1);
        let plan = Plan {
            base: Some(vec!["A".into()]),
            head: vec!["B".into()],
            cfg: &cfg,
            out: t.path().to_path_buf(),
            shim: None,
            alloc_profile: None,
        };
        let fx = Fixture {
            calls: RefCell::new(vec![]),
            fail_on: None,
        };
        let mut log = Vec::new();
        let meta = execute(&fx, &plan, &mut |m| log.push(m.to_owned())).unwrap();
        assert_eq!(
            *fx.calls.borrow(),
            [
                "warm:A",
                "warm:B",
                "collect:A",
                "collect:B",
                "collect:A",
                "collect:B",
                "collect:A",
                "collect:B"
            ]
        );
        assert_eq!(
            store::read_side(t.path(), Side::Base, false).unwrap().len(),
            3
        );
        assert_eq!(
            store::read_side(t.path(), Side::Head, false).unwrap().len(),
            3
        );
        assert_eq!(meta.warnings, ["lock skipped"]);
        assert!(t.path().join("meta.json").is_file());
        assert_eq!(log.len(), 1 + 6);
    }

    #[test]
    fn baseline_mode_runs_head_only() {
        let t = tempfile::tempdir().unwrap();
        let cfg = cfg(2, 0);
        let plan = Plan {
            base: None,
            head: vec!["B".into()],
            cfg: &cfg,
            out: t.path().into(),
            shim: None,
            alloc_profile: None,
        };
        let fx = Fixture {
            calls: RefCell::new(vec![]),
            fail_on: None,
        };
        execute(&fx, &plan, &mut |_| {}).unwrap();
        assert_eq!(*fx.calls.borrow(), ["collect:B", "collect:B"]);
        assert!(!t.path().join("base").exists());
    }

    #[test]
    fn collector_errors_stop_the_run_with_their_exit_code() {
        let t = tempfile::tempdir().unwrap();
        let cfg = cfg(3, 0);
        let plan = Plan {
            base: Some(vec!["A".into()]),
            head: vec!["B".into()],
            cfg: &cfg,
            out: t.path().into(),
            shim: None,
            alloc_profile: None,
        };
        let fx = Fixture {
            calls: RefCell::new(vec![]),
            fail_on: Some(2),
        };
        let e = execute(&fx, &plan, &mut |_| {}).unwrap_err();
        assert_eq!(e.exit_code(), 3);
        assert_eq!(fx.calls.borrow().len(), 2);
    }

    #[test]
    fn shim_lookup_prefers_explicit_path() {
        assert_eq!(
            find_shim(Some(Path::new("/x/y.so"))),
            Some(PathBuf::from("/x/y.so"))
        );
    }
}
