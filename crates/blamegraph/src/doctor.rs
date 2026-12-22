//! `blamegraph doctor`: checks whether this machine and a binary can be profiled, and says
//! what to change when not.

use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::collect::find_program;
use crate::elfcheck::{ElfInfo, inspect};
use crate::error::{EXIT_ENV, EXIT_PASS};
use crate::precise::event_works;

/// Severity of one finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Works.
    Ok,
    /// Not available; something is limited but blamegraph still runs.
    Warn,
    /// Blocks profiling.
    Fail,
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    /// What was checked.
    pub name: String,
    /// Result.
    pub level: Level,
    /// What was found.
    pub detail: String,
    /// What to do about it.
    pub advice: Option<String>,
}

fn check(name: &str, level: Level, detail: impl Into<String>, advice: Option<&str>) -> Check {
    Check {
        name: name.to_owned(),
        level,
        detail: detail.into(),
        advice: advice.map(str::to_owned),
    }
}

/// Judges `kernel.perf_event_paranoid`.
pub fn paranoid_check(value: Option<i32>) -> Check {
    match value {
        None => check(
            "perf_event_paranoid",
            Level::Warn,
            "cannot read /proc/sys/kernel/perf_event_paranoid (not Linux?)",
            None,
        ),
        Some(v) if v <= 1 => check(
            "perf_event_paranoid",
            Level::Ok,
            format!("{v}: user and kernel profiling allowed"),
            None,
        ),
        Some(2) => check(
            "perf_event_paranoid",
            Level::Warn,
            "2: only user-space profiling; system calls are not attributed and tracepoints are \
             unavailable",
            Some(
                "sudo sysctl kernel.perf_event_paranoid=1 (or -1 for the lock metric); in a \
                 container add --cap-add=PERFMON --security-opt seccomp=unconfined",
            ),
        ),
        Some(v) => check(
            "perf_event_paranoid",
            Level::Fail,
            format!("{v}: perf may not be used at all"),
            Some("sudo sysctl kernel.perf_event_paranoid=1"),
        ),
    }
}

/// Judges the binary facts.
pub fn binary_checks(path: &Path, info: &ElfInfo) -> Vec<Check> {
    let n = path.display();
    let mut out = Vec::new();
    if info.has_symtab {
        out.push(check(
            "binary symbols",
            Level::Ok,
            format!("{n} has a symbol table"),
            None,
        ));
    } else {
        out.push(check(
            "binary symbols",
            Level::Fail,
            format!("{n} is stripped: functions will show as [unknown]"),
            Some(
                "do not strip the profiled binary (Rust: strip = false; C: no -s, no `strip`); \
                 keep it in a separate profiling build if release builds must be stripped",
            ),
        ));
    }
    if info.has_debug_info {
        out.push(check("debug info", Level::Ok, "present", None));
    } else {
        out.push(check(
            "debug info",
            Level::Warn,
            "no .debug_info: names still resolve from the symbol table, but DWARF unwinding \
             and inlined-frame information are limited",
            Some("Rust: debug = 1 (or RUSTFLAGS=\"-C debuginfo=1\"); C and C++: -g"),
        ));
    }
    match info.fp_share() {
        None => out.push(check(
            "frame pointers",
            Level::Warn,
            "no function large enough to judge (stripped?)",
            None,
        )),
        Some(s) if s >= 0.5 => out.push(check(
            "frame pointers",
            Level::Ok,
            format!(
                "{:.0}% of {} functions keep a frame pointer",
                s * 100.0,
                info.functions
            ),
            None,
        )),
        Some(s) => out.push(check(
            "frame pointers",
            Level::Warn,
            format!(
                "only {:.0}% of {} functions keep a frame pointer: call stacks recorded with \
                 call_graph = \"fp\" will be short or wrong",
                s * 100.0,
                info.functions
            ),
            Some(
                "rebuild with RUSTFLAGS=\"-C force-frame-pointers=yes\" (Rust) or \
                 -fno-omit-frame-pointer (C, C++), or set run.call_graph = \"dwarf\" or \"auto\"",
            ),
        )),
    }
    if !info.has_eh_frame {
        out.push(check(
            "unwind tables",
            Level::Warn,
            "no .eh_frame: DWARF unwinding will not work",
            Some("do not pass -fno-asynchronous-unwind-tables; Rust: panic = \"unwind\" or -C force-unwind-tables=yes"),
        ));
    }
    out
}

fn stat(event: &str) -> Option<bool> {
    let o = Command::new("perf")
        .args(["stat", "-x,", "-e", event, "--", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .ok()?;
    Some(event_works(
        &String::from_utf8_lossy(&o.stderr),
        o.status.success(),
    ))
}

/// Runs every check. `binary` is an optional program to inspect.
pub fn run(binary: Option<&Path>) -> Vec<Check> {
    let mut v = Vec::new();
    let perf = Command::new("perf").arg("--version").output();
    match perf {
        Ok(o) if o.status.success() => v.push(check(
            "perf",
            Level::Ok,
            String::from_utf8_lossy(&o.stdout).trim().to_owned(),
            None,
        )),
        _ => {
            v.push(check(
                "perf",
                Level::Fail,
                "`perf` was not found or does not run",
                Some("apt install linux-perf (Debian) or linux-tools-generic (Ubuntu)"),
            ));
            return v;
        }
    }
    let paranoid = std::fs::read_to_string("/proc/sys/kernel/perf_event_paranoid")
        .ok()
        .and_then(|s| s.trim().parse().ok());
    v.push(paranoid_check(paranoid));
    for (event, what, advice) in [
        (
            "cpu-clock:u",
            "software CPU clock, used for the cpu metric",
            Some(
                "blamegraph cannot sample here: see perf_event_paranoid and container capabilities",
            ),
        ),
        ("cycles:u", "hardware cycle counter", None),
        (
            "instructions:u",
            "hardware instruction counter, for the instructions metric",
            Some(
                "set run.instructions_source = \"callgrind\" for deterministic counts (needs valgrind)",
            ),
        ),
        (
            "syscalls:sys_enter_futex",
            "futex tracepoint, for the lock metric",
            Some(
                "needs perf_event_paranoid <= -1 or root, and a mounted tracefs; the lock metric is skipped without it",
            ),
        ),
    ] {
        let name = format!("event {}", event.trim_end_matches(":u"));
        let required = event == "cpu-clock:u";
        match stat(event) {
            Some(true) => v.push(check(&name, Level::Ok, what, None)),
            _ => v.push(check(
                &name,
                if required { Level::Fail } else { Level::Warn },
                format!("not available ({what})"),
                advice,
            )),
        }
    }
    if find_program("valgrind").is_some() {
        v.push(check(
            "valgrind",
            Level::Ok,
            "found: the callgrind source is available",
            None,
        ));
    } else {
        v.push(check(
            "valgrind",
            Level::Warn,
            "not found: instructions can only come from a hardware counter",
            Some("apt install valgrind to count instructions deterministically"),
        ));
    }
    if let Some(b) = binary {
        match find_program(&b.to_string_lossy()) {
            None => v.push(check(
                "binary",
                Level::Fail,
                format!("{} not found", b.display()),
                None,
            )),
            Some(p) => match std::fs::read(&p)
                .map_err(|e| e.to_string())
                .and_then(|d| inspect(&d))
            {
                Ok(info) => v.extend(binary_checks(&p, &info)),
                Err(e) => v.push(check(
                    "binary",
                    Level::Warn,
                    format!("not inspected: {e}"),
                    None,
                )),
            },
        }
    }
    v
}

/// Process exit code: environment error when something blocks profiling.
pub fn exit_code(checks: &[Check]) -> i32 {
    if checks.iter().any(|c| c.level == Level::Fail) {
        EXIT_ENV
    } else {
        EXIT_PASS
    }
}

/// Plain-text report.
pub fn render(checks: &[Check]) -> String {
    let mut s = String::new();
    for c in checks {
        let tag = match c.level {
            Level::Ok => "ok  ",
            Level::Warn => "warn",
            Level::Fail => "FAIL",
        };
        s.push_str(&format!("[{tag}] {}: {}\n", c.name, c.detail));
        if let Some(a) = &c.advice {
            s.push_str(&format!("       fix: {a}\n"));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(fp: usize, debug: bool, symtab: bool, eh: bool) -> ElfInfo {
        ElfInfo {
            arch: "x86_64",
            has_symtab: symtab,
            has_debug_info: debug,
            has_eh_frame: eh,
            functions: 100,
            with_frame_pointer: fp,
        }
    }

    fn level<'a>(c: &'a [Check], name: &str) -> &'a Check {
        c.iter().find(|c| c.name == name).unwrap()
    }

    #[test]
    fn paranoid_levels() {
        assert_eq!(paranoid_check(Some(-1)).level, Level::Ok);
        assert_eq!(paranoid_check(Some(1)).level, Level::Ok);
        let two = paranoid_check(Some(2));
        assert_eq!(two.level, Level::Warn);
        assert!(two.advice.unwrap().contains("perf_event_paranoid=1"));
        assert_eq!(paranoid_check(Some(3)).level, Level::Fail);
        assert_eq!(paranoid_check(None).level, Level::Warn);
    }

    #[test]
    fn good_binary_has_no_warnings() {
        let c = binary_checks(Path::new("app"), &info(90, true, true, true));
        assert!(c.iter().all(|c| c.level == Level::Ok), "{c:?}");
    }

    #[test]
    fn missing_frame_pointers_name_the_flags() {
        let c = binary_checks(Path::new("app"), &info(2, true, true, true));
        let fp = level(&c, "frame pointers");
        assert_eq!(fp.level, Level::Warn);
        let a = fp.advice.as_deref().unwrap();
        assert!(a.contains("force-frame-pointers=yes") && a.contains("-fno-omit-frame-pointer"));
    }

    #[test]
    fn stripped_binary_fails_and_missing_debug_info_warns() {
        let c = binary_checks(Path::new("app"), &info(0, false, false, false));
        assert_eq!(level(&c, "binary symbols").level, Level::Fail);
        assert_eq!(level(&c, "debug info").level, Level::Warn);
        assert_eq!(level(&c, "unwind tables").level, Level::Warn);
        assert_eq!(exit_code(&c), EXIT_ENV);
    }

    #[test]
    fn render_lists_fixes() {
        let t = render(&[paranoid_check(Some(2))]);
        assert!(t.starts_with("[warn] perf_event_paranoid"));
        assert!(t.contains("fix: sudo sysctl"));
        assert_eq!(exit_code(&[]), EXIT_PASS);
    }
}
