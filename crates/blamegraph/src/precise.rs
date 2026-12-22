//! The `instructions` metric: instruction counts per function, from the hardware counter via
//! `perf` or, deterministically, from valgrind's callgrind.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use blamegraph_core::callgrind::parse_callgrind;
use blamegraph_core::config::RunConfig;
use blamegraph_core::model::InstrProfile;

use crate::collect::find_program;
use crate::error::{CliError, io_error};

/// Instructions between two samples of the `instructions` event.
pub const INSTR_PERIOD: u64 = 1_000_000;

/// Where instruction counts come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Sampling the hardware `instructions` counter with perf.
    Perf,
    /// Counting every instruction under valgrind.
    Callgrind,
}

/// Whether `perf stat` could count an event, judging by its exit status and the text it
/// printed. Virtual machines and many CI runners print `<not supported>` or `<not counted>`
/// for hardware events.
pub fn event_works(stderr: &str, success: bool) -> bool {
    success && !stderr.contains("<not supported>") && !stderr.contains("<not counted>")
}

/// Whether `perf stat` can count `event` for a trivial command here.
pub fn event_available(event: &str) -> bool {
    Command::new("perf")
        .args(["stat", "-x,", "-e", event, "--", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .is_ok_and(|o| event_works(&String::from_utf8_lossy(&o.stderr), o.status.success()))
}

/// Probes the machine: does `perf` count instructions in user space here?
pub fn hardware_instructions_available() -> bool {
    event_available("instructions:u")
}

/// Chooses the source for the configured `run.instructions_source`.
///
/// # Errors
/// Returns an environment error when `auto` finds neither a hardware counter nor valgrind, or
/// when an explicitly requested source is unavailable.
pub fn resolve_source(cfg: &RunConfig) -> Result<Source, CliError> {
    let have_valgrind = find_program("valgrind").is_some();
    let need_valgrind = || {
        CliError::Env(
            "the callgrind source needs valgrind. Install it (for example `apt install valgrind`) \
             or set run.instructions_source = \"perf\" on a machine with hardware counters."
                .into(),
        )
    };
    match cfg.instructions_source.as_str() {
        "perf" => Ok(Source::Perf),
        "callgrind" if have_valgrind => Ok(Source::Callgrind),
        "callgrind" => Err(need_valgrind()),
        _ if hardware_instructions_available() => Ok(Source::Perf),
        _ if have_valgrind => Ok(Source::Callgrind),
        _ => Err(CliError::Env(
            "no source for the `instructions` metric: this machine has no usable hardware \
             instruction counter (common in virtual machines) and valgrind is not installed. \
             Install valgrind to count instructions deterministically. Run `blamegraph doctor`."
                .into(),
        )),
    }
}

/// Arguments for valgrind to write one callgrind profile to `out`.
pub fn callgrind_args(out: &Path, command: &[String]) -> Vec<String> {
    let mut a = vec![
        "--tool=callgrind".to_owned(),
        format!("--callgrind-out-file={}", out.display()),
        // One thread at a time in a fixed order keeps counts reproducible.
        "--fair-sched=yes".to_owned(),
        "-q".to_owned(),
        "--".to_owned(),
    ];
    a.extend(command.iter().cloned());
    a
}

/// Runs `command` once under callgrind. Returns the profile and the wall time in seconds.
///
/// # Errors
/// Fails when valgrind cannot start, the command fails or the profile cannot be read.
pub fn run_callgrind(command: &[String], tmp: &Path) -> Result<(InstrProfile, f64), CliError> {
    let out = tmp.join("callgrind.out");
    let start = Instant::now();
    let o = Command::new("valgrind")
        .args(callgrind_args(&out, command))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| CliError::Env(format!("cannot start valgrind: {e}")))?;
    let wall = start.elapsed().as_secs_f64();
    if !o.status.success() {
        return Err(CliError::Usage(format!(
            "`{}` failed under callgrind ({}): {}",
            command.join(" "),
            o.status,
            String::from_utf8_lossy(&o.stderr).trim()
        )));
    }
    let text = std::fs::read_to_string(&out).map_err(|e| io_error("read", &out, &e))?;
    let profile = parse_callgrind(&text)
        .map_err(|e| CliError::Env(format!("cannot read the callgrind profile: {e}")))?;
    if profile.is_empty() {
        return Err(CliError::Env(
            "callgrind counted no instructions; was the program run at all?".into(),
        ));
    }
    Ok((profile, wall))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_working_counter() {
        assert!(event_works(
            "123456789,,instructions:u,1000,100.00,,\n",
            true
        ));
        assert!(!event_works(
            "<not supported>,,instructions:u,0,100.00,,\n",
            true
        ));
        assert!(!event_works(
            "<not counted>,,instructions:u,0,0.00,,\n",
            true
        ));
        assert!(!event_works("Error: event not found", false));
    }

    #[test]
    fn callgrind_arguments() {
        let a = callgrind_args(Path::new("/t/cg.out"), &["app".into(), "x".into()]);
        assert!(a.contains(&"--callgrind-out-file=/t/cg.out".to_owned()));
        assert_eq!(&a[a.len() - 3..], ["--", "app", "x"]);
    }

    #[test]
    fn explicit_perf_source_needs_no_probe() {
        let c = RunConfig {
            instructions_source: "perf".into(),
            ..RunConfig::default()
        };
        assert_eq!(resolve_source(&c).unwrap(), Source::Perf);
    }
}
