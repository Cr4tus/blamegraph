//! Records what the runner offers: kernel, CPU, perf and which events work.

use std::process::Command;

use crate::model::{EventProbe, Probe};

/// Whether `perf stat` counted an event, from its exit status and stderr.
pub fn event_ok(exit_ok: bool, stderr: &str) -> (bool, String) {
    if !exit_ok {
        let line = stderr
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("failed");
        return (false, line.trim().chars().take(120).collect());
    }
    for bad in ["<not supported>", "<not counted>"] {
        if stderr.contains(bad) {
            return (false, bad.trim_matches(['<', '>']).to_owned());
        }
    }
    (true, String::new())
}

/// Value of `key` in `/proc/cpuinfo` style text (first occurrence).
pub fn cpuinfo_field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == key).then(|| v.trim().to_owned())
    })
}

fn run(cmd: &str, args: &[&str]) -> Option<(bool, String, String)> {
    let o = Command::new(cmd).args(args).output().ok()?;
    Some((
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        String::from_utf8_lossy(&o.stderr).trim().to_owned(),
    ))
}

/// Events probed with `perf stat`.
pub const EVENTS: &[&str] = &[
    "cpu-clock",
    "task-clock",
    "cycles",
    "instructions",
    "syscalls:sys_enter_futex",
];

/// Probes the current machine. Missing information becomes an empty string.
pub fn probe(runner: &str, job: &str, ts: u64) -> Probe {
    let read = |p: &str| {
        std::fs::read_to_string(p)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let cpuinfo = read("/proc/cpuinfo");
    let cpu_model = cpuinfo_field(&cpuinfo, "model name")
        .or_else(|| cpuinfo_field(&cpuinfo, "Model"))
        .or_else(|| cpuinfo_field(&cpuinfo, "CPU part"))
        .unwrap_or_default();
    let flags = cpuinfo_field(&cpuinfo, "flags")
        .or_else(|| cpuinfo_field(&cpuinfo, "Features"))
        .unwrap_or_default();
    let events = EVENTS
        .iter()
        .map(|e| {
            let (ok, note) = match run("perf", &["stat", "-e", e, "--", "true"]) {
                Some((ok, _, err)) => event_ok(ok, &err),
                None => (false, "perf not found".to_owned()),
            };
            EventProbe {
                event: (*e).to_owned(),
                ok,
                note,
            }
        })
        .collect();
    Probe {
        runner: runner.to_owned(),
        job: job.to_owned(),
        ts,
        image_os: std::env::var("ImageOS").unwrap_or_default(),
        image_version: std::env::var("ImageVersion").unwrap_or_default(),
        kernel: run("uname", &["-r"]).map(|r| r.1).unwrap_or_default(),
        arch: std::env::consts::ARCH.to_owned(),
        cpu_model,
        cpus: std::thread::available_parallelism().map_or(0, usize::from),
        hypervisor: flags.split_whitespace().any(|f| f == "hypervisor")
            || !read("/sys/hypervisor/type").is_empty()
            || cpuinfo.contains("hypervisor"),
        perf_event_paranoid: read("/proc/sys/kernel/perf_event_paranoid"),
        perf_version: run("perf", &["--version"]).map(|r| r.1).unwrap_or_default(),
        events,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_event_is_ok() {
        assert_eq!(
            event_ok(true, "1000,,cycles,5000,100.00,,"),
            (true, String::new())
        );
    }

    #[test]
    fn unsupported_event_is_reported() {
        let (ok, note) = event_ok(true, "<not supported>,,cycles,0,0.00,,");
        assert!(!ok);
        assert_eq!(note, "not supported");
        assert!(!event_ok(true, "<not counted>,,cycles").0);
    }

    #[test]
    fn failed_perf_keeps_first_line_of_the_error() {
        let (ok, note) = event_ok(
            false,
            "\nError:\nAccess to performance monitoring is restricted",
        );
        assert!(!ok);
        assert_eq!(note, "Error:");
    }

    #[test]
    fn reads_cpuinfo_fields() {
        let t = "processor\t: 0\nmodel name\t: AMD EPYC 7763\nflags\t\t: fpu hypervisor\n";
        assert_eq!(
            cpuinfo_field(t, "model name").as_deref(),
            Some("AMD EPYC 7763")
        );
        assert_eq!(cpuinfo_field(t, "flags").as_deref(), Some("fpu hypervisor"));
        assert_eq!(cpuinfo_field(t, "Model"), None);
    }
}
