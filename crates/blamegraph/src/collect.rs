//! Collecting one run of one command. The `perf` subprocess lives behind [`Collector`] so
//! that everything above it can be tested with canned data.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use blamegraph_core::config::RunConfig;
use blamegraph_core::folded::Folded;
use blamegraph_core::model::{InstrProfile, RunData, parse_latencies};
use blamegraph_core::perfscript::{ScriptOptions, parse_perf_script};
use blamegraph_core::stacks::{Grade, assess};

use crate::error::{CliError, io_error};
use crate::{callgraph, precise};

/// Environment variable through which a program can write per-operation latencies.
pub const LATENCY_ENV: &str = "BLAMEGRAPH_LATENCY_FILE";
/// Environment variable read by the allocation shim: where to write its report.
pub const ALLOC_ENV: &str = "BLAMEGRAPH_ALLOC_OUT";

/// What to run and what to measure.
pub struct Request<'a> {
    /// Program and arguments.
    pub command: &'a [String],
    /// Collection settings.
    pub cfg: &'a RunConfig,
    /// Path to the allocation shim, if the `alloc` metric is on.
    pub shim: Option<&'a Path>,
    /// Allocation profile the command writes itself (`--alloc-profile`), used instead of the shim.
    pub alloc_profile: Option<&'a Path>,
}

/// One collected run and any non-fatal problems.
pub struct Collected {
    /// The data.
    pub data: RunData,
    /// Messages about metrics that had to be skipped.
    pub warnings: Vec<String>,
}

/// Source of run data.
pub trait Collector {
    /// Runs the command once with profiling and returns what was measured.
    fn collect(&self, req: &Request<'_>) -> Result<Collected, CliError>;
    /// Runs the command once without measuring, to warm caches.
    fn warm_up(&self, command: &[String]) -> Result<(), CliError>;
}

/// Splits a command line into words. Supports single quotes, double quotes and backslash
/// escapes outside single quotes; no variable expansion.
pub fn split_command(s: &str) -> Result<Vec<String>, CliError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut started = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(ch) => cur.push(ch),
                        None => {
                            return Err(CliError::Usage(format!("unterminated quote in `{s}`")));
                        }
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(ch) => cur.push(ch),
                            None => {
                                return Err(CliError::Usage(format!(
                                    "trailing backslash in `{s}`"
                                )));
                            }
                        },
                        Some(ch) => cur.push(ch),
                        None => {
                            return Err(CliError::Usage(format!("unterminated quote in `{s}`")));
                        }
                    }
                }
            }
            '\\' => {
                started = true;
                cur.push(chars.next().unwrap_or('\\'));
            }
            c if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                started = true;
                cur.push(c);
            }
        }
    }
    if started {
        out.push(cur);
    }
    if out.is_empty() {
        return Err(CliError::Usage("the command is empty".into()));
    }
    Ok(out)
}

/// Finds an executable by name, searching `PATH` unless the name contains a slash.
pub fn find_program(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Turns `perf` stderr into an actionable message, if it indicates a permission problem.
pub fn classify_perf_error(stderr: &str) -> Option<String> {
    let s = stderr.to_ascii_lowercase();
    if s.contains("perf_event_paranoid")
        || s.contains("permission denied")
        || s.contains("not permitted")
        || s.contains("access to performance monitoring")
    {
        Some(
            "perf is not allowed to sample on this machine. Lower the restriction with \
             `sudo sysctl kernel.perf_event_paranoid=1`, or run in a container with \
             `--cap-add=PERFMON` (or `--privileged`). See docs/ci-setup.md."
                .to_owned(),
        )
    } else {
        None
    }
}

/// Collector that uses the real `perf` binary.
///
/// When `perf_event_paranoid` forbids kernel profiling (the default of 2 on many distributions
/// and in many containers), it falls back to user-space sampling: the event gets the `:u`
/// modifier, only user-space call chains are recorded and `perf record` is told not to open the
/// system-wide BPF side-band event, which needs `CAP_PERFMON`. The choice is remembered, and a
/// warning is attached to the run that triggered it.
#[derive(Default)]
pub struct PerfCollector {
    user_only: AtomicBool,
    /// Call-graph argument chosen by `call_graph = "auto"`, remembered for later runs.
    auto_graph: std::sync::Mutex<Option<String>>,
}

fn check_command(command: &[String]) -> Result<(), CliError> {
    let prog = &command[0];
    if find_program(prog).is_none() {
        return Err(CliError::Usage(format!(
            "command not found: `{prog}`. Give a path or a program on PATH."
        )));
    }
    Ok(())
}

fn perf(args: &[&str], stdout_piped: bool) -> Result<std::process::Output, CliError> {
    let mut cmd = Command::new("perf");
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::piped());
    cmd.stdout(if stdout_piped {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CliError::Env(
                "`perf` was not found. Install it (for example `apt install linux-perf` or \
                 `linux-tools-generic`) and make sure it is on PATH."
                    .into(),
            )
        } else {
            CliError::Env(format!("cannot start perf: {e}"))
        }
    })
}

impl PerfCollector {
    /// Records `event`. With `user_fallback`, a permission failure is retried once in
    /// user-space-only mode (see the type docs).
    fn record(
        &self,
        req: &Request<'_>,
        tmp: &Path,
        event: &str,
        env: &[(&str, &Path)],
        opts: ScriptOptions,
        user_fallback: bool,
    ) -> Result<(Folded, f64), CliError> {
        let user = user_fallback && self.user_only.load(Ordering::Relaxed);
        match self.record_once(req, tmp, event, env, opts, user) {
            Err((_, true)) if user_fallback && !user => {
                self.user_only.store(true, Ordering::Relaxed);
                self.record_once(req, tmp, event, env, opts, true)
                    .map_err(|(e, _)| e)
            }
            other => other.map_err(|(e, _)| e),
        }
    }

    fn graph_spec(&self, req: &Request<'_>) -> String {
        match self.auto_graph.lock() {
            Ok(g) if req.cfg.call_graph == "auto" && g.is_some() => g.clone().unwrap_or_default(),
            _ => crate::callgraph::spec(req.cfg),
        }
    }

    fn auto_choice_pending(&self) -> bool {
        self.auto_graph.lock().is_ok_and(|g| g.is_none())
    }

    /// Remembers the outcome of the `auto` probe; `None` means frame pointers are fine.
    fn set_auto_choice(&self, dwarf: Option<String>) {
        if let Ok(mut g) = self.auto_graph.lock() {
            *g = Some(dwarf.unwrap_or_else(|| "fp".to_owned()));
        }
    }

    /// One `perf record` and `perf script`. The error carries whether it was a permission
    /// problem.
    fn record_once(
        &self,
        req: &Request<'_>,
        tmp: &Path,
        event: &str,
        env: &[(&str, &Path)],
        opts: ScriptOptions,
        user_only: bool,
    ) -> Result<(Folded, f64), (CliError, bool)> {
        let event = if user_only {
            format!("{event}:u")
        } else {
            event.to_owned()
        };
        let data = tmp.join(format!("{}.data", event.replace(':', "_")));
        let data_s = data.to_string_lossy().into_owned();
        let hz = req.cfg.sample_hz.to_string();
        let period = crate::precise::INSTR_PERIOD.to_string();
        // The instructions event is sampled every N instructions, other events at a frequency.
        let (rate_flag, rate) = if event.starts_with("instructions") {
            ("-c", period.as_str())
        } else {
            ("-F", hz.as_str())
        };
        let graph = self.graph_spec(req);
        let mut args: Vec<&str> = vec![
            "record",
            "-q",
            rate_flag,
            rate,
            "-e",
            &event,
            "--call-graph",
            &graph,
            "-o",
            &data_s,
        ];
        if user_only {
            args.extend(["--user-callchains", "--no-bpf-event"]);
        }
        args.push("--");
        args.extend(req.command.iter().map(String::as_str));
        let mut cmd = Command::new("perf");
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let start = Instant::now();
        let out = cmd.output().map_err(|e| {
            let msg = if e.kind() == std::io::ErrorKind::NotFound {
                "`perf` was not found. Install linux-perf or linux-tools and put it on PATH."
                    .to_owned()
            } else {
                format!("cannot start perf: {e}")
            };
            (CliError::Env(msg), false)
        })?;
        let wall = start.elapsed().as_secs_f64();
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || !data.exists() {
            let perm = classify_perf_error(&stderr);
            let msg = perm.clone().unwrap_or_else(|| {
                format!("perf record failed ({}): {}", out.status, stderr.trim())
            });
            return Err((CliError::Env(msg), perm.is_some()));
        }
        // `--no-inline` keeps the frames the symbol table knows. Expanding inlined frames would
        // report a leaf such as `<u64>::wrapping_add` instead of the function that contains it,
        // and inlining choices differ between builds, which would show up as false changes.
        let mut sargs = vec!["script", "--no-inline", "-i", data_s.as_str()];
        if !req.cfg.demangle {
            sargs.push("--no-demangle");
        }
        let script = perf(&sargs, true).map_err(|e| (e, false))?;
        if !script.status.success() {
            return Err((
                CliError::Env(format!(
                    "perf script failed: {}",
                    String::from_utf8_lossy(&script.stderr).trim()
                )),
                false,
            ));
        }
        Ok((
            parse_perf_script(&String::from_utf8_lossy(&script.stdout), opts),
            wall,
        ))
    }

    fn plain(&self, command: &[String], env: &[(&str, &Path)]) -> Result<f64, CliError> {
        let mut cmd = Command::new(&command[0]);
        cmd.args(&command[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let start = Instant::now();
        let out = cmd
            .output()
            .map_err(|e| CliError::Usage(format!("cannot run `{}`: {e}", command[0])))?;
        let wall = start.elapsed().as_secs_f64();
        if !out.status.success() {
            return Err(CliError::Usage(format!(
                "`{}` exited with {}: {}",
                command.join(" "),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(wall)
    }
}

impl Collector for PerfCollector {
    fn collect(&self, req: &Request<'_>) -> Result<Collected, CliError> {
        check_command(req.command)?;
        let tmp = tempdir()?;
        let mut warnings = Vec::new();
        let mut data = RunData {
            sample_hz: f64::from(req.cfg.sample_hz),
            ..RunData::default()
        };
        let latency_file = tmp.join("latency.txt");

        let cpu_opts = ScriptOptions::default();
        if req.cfg.deterministic_only() {
            // Only callgrind counts are compared; no sampling run is needed.
            data.wall_secs = 0.0;
        } else {
            let (mut cpu, mut wall) = self.record(
                req,
                &tmp,
                "cpu-clock",
                &[(LATENCY_ENV, &latency_file)],
                cpu_opts,
                true,
            )?;
            if req.cfg.call_graph == "auto" && self.auto_choice_pending() {
                let q = assess(&cpu, &blamegraph_core::config::QualityConfig::default());
                let dwarf = matches!(q.grade, Grade::Degraded | Grade::Poor);
                self.set_auto_choice(
                    dwarf.then(|| callgraph::dwarf_spec(req.cfg.dwarf_stack_bytes)),
                );
                if dwarf {
                    warnings.push(format!(
                        "call_graph = \"auto\": frame-pointer stacks were unusable ({:.0}% of \
                         samples), switched to DWARF unwinding. Building with frame pointers is \
                         cheaper; run `blamegraph doctor`.",
                        q.bad_share * 100.0
                    ));
                    (cpu, wall) = self.record(
                        req,
                        &tmp,
                        "cpu-clock",
                        &[(LATENCY_ENV, &latency_file)],
                        cpu_opts,
                        true,
                    )?;
                }
            }
            if self.user_only.load(Ordering::Relaxed) {
                warnings.push(
                    "perf may not profile the kernel here (kernel.perf_event_paranoid is above \
                     1), so only user-space samples were recorded; time spent in system calls \
                     is not attributed"
                        .to_owned(),
                );
            }
            if cpu.is_empty() {
                return Err(CliError::Env(
                    "perf recorded no samples. The program may be too short or exited \
                     immediately; make it run longer or raise `run.sample_hz`."
                        .into(),
                ));
            }
            data.wall_secs = wall;
            data.cpu = Some(cpu);
        }

        if req.cfg.wants("instructions") {
            match precise::resolve_source(req.cfg)? {
                precise::Source::Callgrind => {
                    let (profile, wall) = precise::run_callgrind(req.command, &tmp)?;
                    if req.cfg.deterministic_only() {
                        data.wall_secs = wall;
                    }
                    data.instr = Some(profile);
                }
                precise::Source::Perf => {
                    let (folded, _) =
                        self.record(req, &tmp, "instructions", &[], cpu_opts, true)?;
                    if folded.is_empty() {
                        return Err(CliError::Env(
                            "perf recorded no instruction samples; the machine may have no \
                             hardware counter. Set run.instructions_source = \"callgrind\"."
                                .into(),
                        ));
                    }
                    data.instr = Some(InstrProfile::from_folded(
                        &folded,
                        precise::INSTR_PERIOD as f64,
                    ));
                }
            }
        }

        if let Ok(text) = std::fs::read_to_string(&latency_file) {
            data.latencies_ms = Some(parse_latencies(&text).map_err(|e| {
                CliError::Usage(format!("latency file written by the program: {e}"))
            })?);
        }

        if req.cfg.metrics.iter().any(|m| m == "alloc") {
            crate::alloc_run::collect(req, &tmp, &mut data, &mut warnings)?;
        }

        if req.cfg.metrics.iter().any(|m| m == "lock") {
            let opts = ScriptOptions {
                skip_kernel: true,
                skip_dso_containing: &["libc.so", "libpthread", "ld-linux", "libc-"],
                skip_symbol_prefixes: &[
                    "std::", "core::", "pthread_", "__lll_", "__futex", "syscall",
                ],
                ..ScriptOptions::default()
            };
            match self.record(req, &tmp, "syscalls:sys_enter_futex", &[], opts, false) {
                Ok((lock, _)) => data.lock = Some(lock),
                Err(e) => warnings.push(format!(
                    "lock contention skipped: {e} (the futex tracepoint needs root or \
                     perf_event_paranoid <= -1, and tracefs)."
                )),
            }
        }

        if req.cfg.metrics.iter().any(|m| m == "latency") && data.latencies_ms.is_none() {
            let mut v = Vec::with_capacity(req.cfg.latency_iterations);
            for _ in 0..req.cfg.latency_iterations {
                v.push(self.plain(req.command, &[])? * 1000.0);
            }
            data.latencies_ms = Some(v);
        }
        let _ = std::fs::remove_dir_all(&tmp);
        Ok(Collected { data, warnings })
    }

    fn warm_up(&self, command: &[String]) -> Result<(), CliError> {
        check_command(command)?;
        self.plain(command, &[]).map(|_| ())
    }
}

/// Parses the shim report: `stack count bytes` per line.
pub fn parse_alloc_report(text: &str) -> Result<(Folded, Folded), CliError> {
    let (mut count, mut bytes) = (Folded::new(), Folded::new());
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || {
            CliError::Usage(format!(
                "allocation report line {}: expected `stack count bytes`",
                i + 1
            ))
        };
        let (rest, b) = line.rsplit_once(' ').ok_or_else(bad)?;
        let (stack, c) = rest.rsplit_once(' ').ok_or_else(bad)?;
        let (c, b): (u64, u64) = (c.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?);
        count.add(stack, c);
        bytes.add(stack, b);
    }
    Ok((count, bytes))
}

fn tempdir() -> Result<PathBuf, CliError> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "blamegraph-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).map_err(|e| io_error("create", &dir, &e))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_commands() {
        assert_eq!(split_command("a b  c").unwrap(), ["a", "b", "c"]);
        assert_eq!(
            split_command("a 'b c' \"d e\"").unwrap(),
            ["a", "b c", "d e"]
        );
        assert_eq!(split_command("a \"\" b").unwrap(), ["a", "", "b"]);
        assert_eq!(split_command("a\\ b").unwrap(), ["a b"]);
        assert_eq!(split_command("x \"a\\\"b\"").unwrap(), ["x", "a\"b"]);
        assert!(split_command("").is_err());
        assert!(split_command("   ").is_err());
        assert!(split_command("a 'b").is_err());
        assert!(split_command("a \"b").is_err());
    }

    #[test]
    fn classifies_permission_errors() {
        let e = classify_perf_error(
            "Error:\nNo permission to enable cpu-clock event.\nperf_event_paranoid setting is 2",
        )
        .unwrap();
        assert!(e.contains("perf_event_paranoid"));
        assert!(classify_perf_error("Operation not permitted").is_some());
        assert!(classify_perf_error("something else").is_none());
    }

    /// Report written by the real shim for `testbed alloc head` (Debian bookworm, aarch64).
    #[test]
    fn parses_real_shim_report() {
        let text = include_str!("../tests/fixtures/shim-alloc-report.txt");
        let (c, b) = parse_alloc_report(text).unwrap();
        let counts = c.self_counts();
        let bytes = b.self_counts();
        assert_eq!(counts["render"], 160_000);
        assert_eq!(bytes["render"], 20_480_000);
        assert_eq!(counts["build_index"], 2_400_001);
        assert_eq!(bytes["build_index"], 172_800_000);
    }

    /// Written by the current shim for `blamegraph-shim/tests/c/hooks.c` (Debian bookworm,
    /// aarch64), which allocates a known number of times from each `do_*` function.
    #[test]
    fn parses_shim_report_of_the_hook_program() {
        let text = include_str!("../tests/fixtures/shim-hooks-report.txt");
        assert!(text.starts_with("# source blamegraph-shim\n# frees "));
        let (c, b) = parse_alloc_report(text).unwrap();
        let sum = |f: &Folded, leaf: &str| -> u64 {
            f.iter()
                .filter(|(s, _)| s.ends_with(leaf))
                .map(|(_, w)| w)
                .sum()
        };
        assert_eq!(sum(&c, ";do_malloc"), 7);
        assert_eq!(sum(&b, ";do_malloc"), 700);
        assert_eq!(sum(&c, ";do_realloc"), 8);
        assert_eq!(sum(&b, ";do_realloc"), 28_008);
        assert_eq!(sum(&b, ";do_posix_memalign"), 4480);
    }

    /// Written by `blamegraph-alloc` in a static musl program (`examples/regress base 0`).
    #[test]
    fn parses_report_of_the_allocator_crate() {
        let text = include_str!("../tests/fixtures/alloc-crate-report.txt");
        assert!(text.starts_with("# source blamegraph-alloc\n"));
        let (c, b) = parse_alloc_report(text).unwrap();
        assert_eq!(c.total(), 100_005);
        assert!(b.total() > 6_400_000);
        // Unnamed frames keep the `module+0xoffset` form that blamegraph resolves later.
        assert!(
            c.iter()
                .all(|(s, _)| s.split(';').all(|f| f.starts_with("regress+0x")))
        );
    }

    #[test]
    fn parses_alloc_report() {
        let (c, b) = parse_alloc_report("main;f 3 96\n# c\nmain;g;h 1 1024\n").unwrap();
        assert_eq!(c.total(), 4);
        assert_eq!(b.self_counts()["h"], 1024);
        assert!(parse_alloc_report("main;f 3\n").is_err());
        assert!(parse_alloc_report("main;f x y\n").is_err());
        assert!(parse_alloc_report("").unwrap().0.is_empty());
    }

    #[test]
    fn finds_programs() {
        assert!(find_program("definitely-not-a-program-xyz").is_none());
        assert!(find_program("/nonexistent/prog").is_none());
        assert!(find_program("sh").is_some());
    }

    #[test]
    fn missing_command_is_a_usage_error() {
        let e = check_command(&["definitely-not-a-program-xyz".to_owned()]).unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(e.to_string().contains("command not found"));
    }

    #[test]
    fn warm_up_reports_failing_command() {
        let e = PerfCollector::default()
            .warm_up(&["sh".into(), "-c".into(), "exit 3".into()])
            .unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(
            PerfCollector::default()
                .warm_up(&["sh".into(), "-c".into(), "exit 0".into()])
                .is_ok()
        );
    }
}
