//! The allocation metric of one run: choosing how to measure it, running the program, and
//! turning the result into folded stacks.
//!
//! In order of preference: a profile the program writes itself (`--alloc-profile`), the
//! program's own `blamegraph-alloc` recorder, and the `LD_PRELOAD` shim. Before using the shim
//! the program is inspected, so that a program it cannot see produces an explanation instead of
//! a column of zeros.

use std::path::Path;
use std::process::{Command, Stdio};

use blamegraph_core::folded::Folded;
use blamegraph_core::model::RunData;

use crate::alloc_support::{
    Support, assess_bytes, dynamic_allocator_note, empty_report_message, resolve_executable,
};
use crate::collect::{ALLOC_ENV, Request, parse_alloc_report};
use crate::error::{CliError, io_error};
use crate::pprof;
use crate::symbolize::{Symbolizer, demangle_report};

/// Environment variable naming the profile file a program should write for `--alloc-profile`.
pub const PROFILE_ENV: &str = "BLAMEGRAPH_ALLOC_PROFILE";

/// Measures allocations for one run and stores them in `data`. Problems that make the metric
/// unavailable or partial are added to `warnings`; they do not fail the run.
pub fn collect(
    req: &Request<'_>,
    tmp: &Path,
    data: &mut RunData,
    warnings: &mut Vec<String>,
) -> Result<(), CliError> {
    if let Some(profile) = req.alloc_profile {
        return from_profile(req, profile, data, warnings);
    }

    let exe = resolve_executable(&req.command[0]);
    let bytes = exe.as_ref().and_then(|p| std::fs::read(p).ok());
    let support = bytes.as_deref().map_or(Support::Unknown, assess_bytes);
    if let Some(m) = support.message() {
        warnings.push(m);
    }
    if support.is_unavailable() {
        return Ok(());
    }
    if let Some(n) = bytes.as_deref().and_then(dynamic_allocator_note) {
        warnings.push(n);
    }

    let out = tmp.join("alloc.txt");
    let mut cmd = Command::new(&req.command[0]);
    cmd.args(&req.command[1..]).env(ALLOC_ENV, &out);
    if support != Support::Native {
        let shim = req.shim.ok_or_else(|| {
            CliError::Env(
                "the `alloc` metric needs the allocation shim, libblamegraph_shim.so. \
                 Pass --shim or set BLAMEGRAPH_SHIM."
                    .into(),
            )
        })?;
        cmd.env("LD_PRELOAD", shim);
    }
    run_quietly(&mut cmd, req, "the allocation recorder")?;

    let Ok(text) = std::fs::read_to_string(&out) else {
        warnings.push(empty_report_message(Path::new(&req.command[0])));
        return Ok(());
    };
    let text = name_frames(&text, exe.as_deref(), bytes.as_deref(), warnings);
    let (count, bytes) = parse_alloc_report(&text)?;
    store(count, bytes, req, data, warnings);
    Ok(())
}

fn from_profile(
    req: &Request<'_>,
    profile: &Path,
    data: &mut RunData,
    warnings: &mut Vec<String>,
) -> Result<(), CliError> {
    // A stale file from the previous run must not be mistaken for this run's profile.
    if profile.exists() {
        std::fs::remove_file(profile).map_err(|e| io_error("remove", profile, &e))?;
    }
    let mut cmd = Command::new(&req.command[0]);
    cmd.args(&req.command[1..]).env(PROFILE_ENV, profile);
    run_quietly(&mut cmd, req, "the allocation profile run")?;
    let bytes = std::fs::read(profile).map_err(|_| {
        CliError::Usage(format!(
            "`{}` did not write the allocation profile {}. The program must write it when it \
             runs; its path is also in the {PROFILE_ENV} environment variable.",
            req.command.join(" "),
            profile.display()
        ))
    })?;
    let (count, bytes) = pprof::parse_any(&bytes)?;
    store(count, bytes, req, data, warnings);
    Ok(())
}

fn run_quietly(cmd: &mut Command, req: &Request<'_>, what: &str) -> Result<(), CliError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let o = cmd
        .output()
        .map_err(|e| CliError::Usage(format!("cannot run `{}`: {e}", req.command[0])))?;
    if o.status.success() {
        return Ok(());
    }
    Err(CliError::Usage(format!(
        "`{}` failed under {what}: {}",
        req.command.join(" "),
        String::from_utf8_lossy(&o.stderr).trim()
    )))
}

/// Replaces `module+0xoffset` frames by function names where the executable has symbols, and
/// demangles Rust names either way.
fn name_frames(
    text: &str,
    exe: Option<&Path>,
    bytes: Option<&[u8]>,
    warnings: &mut Vec<String>,
) -> String {
    let module = exe
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned());
    if let (Some(module), Some(bytes)) = (module.as_deref(), bytes) {
        if let Some(s) = Symbolizer::new(module, bytes) {
            return s.apply(text);
        }
        let marker = format!("{module}+0x");
        if text.contains(&marker) {
            warnings.push(format!(
                "{module} has no symbol table (it is stripped), so allocation stacks show \
                 `{module}+0xoffset` instead of function names; build with symbols to get names"
            ));
        }
    }
    demangle_report(text)
}

/// Stores a measured pair, or explains why it is empty instead of storing zeros.
fn store(
    count: Folded,
    bytes: Folded,
    req: &Request<'_>,
    data: &mut RunData,
    warnings: &mut Vec<String>,
) {
    if count.is_empty() {
        warnings.push(empty_report_message(Path::new(&req.command[0])));
        return;
    }
    data.alloc_count = Some(count);
    data.alloc_bytes = Some(bytes);
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::elf::testing::{Sym, build};
    use blamegraph_core::config::RunConfig;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, name: &str, body: &str) -> String {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p.to_string_lossy().into_owned()
    }

    fn run(
        command: &[String],
        profile: Option<&Path>,
        shim: Option<&Path>,
    ) -> (Result<(), CliError>, RunData, Vec<String>) {
        let cfg = RunConfig::default();
        let req = Request {
            command,
            cfg: &cfg,
            shim,
            alloc_profile: profile,
        };
        let tmp = tempfile::tempdir().unwrap();
        let (mut data, mut warnings) = (RunData::default(), Vec::new());
        let r = collect(&req, tmp.path(), &mut data, &mut warnings);
        (r, data, warnings)
    }

    #[test]
    fn text_profile_written_by_the_program_is_used_and_stale_files_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("p.txt");
        std::fs::write(&profile, "stale;stack 99 99\n").unwrap();
        let app = script(
            dir.path(),
            "app",
            "echo 'main;f 3 96' > \"$BLAMEGRAPH_ALLOC_PROFILE\"",
        );
        let (r, data, warnings) = run(&[app], Some(&profile), None);
        r.unwrap();
        assert!(warnings.is_empty());
        let count: Vec<_> = data.alloc_count.as_ref().unwrap().iter().collect();
        assert_eq!(count, [("main;f", 3)]);
        assert_eq!(data.alloc_bytes.unwrap().total(), 96);
    }

    #[test]
    fn a_program_that_writes_no_profile_is_an_error_that_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let app = script(dir.path(), "app", "true");
        let profile = dir.path().join("p.pb.gz");
        let (r, data, _) = run(&[app], Some(&profile), None);
        let e = r.unwrap_err().to_string();
        assert!(
            e.contains("did not write the allocation profile") && e.contains(PROFILE_ENV),
            "{e}"
        );
        assert!(data.alloc_count.is_none());
    }

    #[test]
    fn a_failing_program_reports_its_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let app = script(dir.path(), "app", "echo boom >&2; exit 3");
        let (r, _, _) = run(&[app], Some(&dir.path().join("p")), None);
        assert!(r.unwrap_err().to_string().contains("boom"));
    }

    #[test]
    fn unavailable_programs_get_a_warning_and_no_data_and_are_not_run() {
        let dir = tempfile::tempdir().unwrap();
        // A static ELF; running it would fail, which shows it is not executed.
        let exe = dir.path().join("static-app");
        std::fs::write(
            &exe,
            build(
                None,
                &[],
                &[Sym("__libc_setup_tls", 1, 1, true, true)],
                &[],
                2,
            ),
        )
        .unwrap();
        let (r, data, warnings) = run(
            &[exe.to_string_lossy().into_owned()],
            None,
            Some(Path::new("/nonexistent.so")),
        );
        r.unwrap();
        assert!(data.alloc_count.is_none() && data.alloc_bytes.is_none());
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0]
                .starts_with("allocation metric unavailable: the program is statically linked"),
            "{warnings:?}"
        );
    }

    #[test]
    fn scripts_run_under_the_shim_and_frames_are_demangled() {
        let dir = tempfile::tempdir().unwrap();
        let app = script(
            dir.path(),
            "app",
            "echo 'main;_ZN3app5build17h0123456789abcdefE;__rust_alloc 2 128' >> \"$BLAMEGRAPH_ALLOC_OUT\"",
        );
        // A script is `Unknown` to the inspection, so it needs the shim; check that path's error.
        let (r, _, _) = run(std::slice::from_ref(&app), None, None);
        assert!(r.unwrap_err().to_string().contains("allocation shim"));
        // With a fake shim path the script runs (LD_PRELOAD of a missing file only warns).
        let (r, data, _) = run(&[app], None, Some(Path::new("/nonexistent.so")));
        r.unwrap();
        let count: Vec<_> = data.alloc_count.as_ref().unwrap().iter().collect();
        assert_eq!(count, [("main;app::build", 2)]);
    }

    #[test]
    fn an_empty_report_is_explained_not_stored_as_zeros() {
        let dir = tempfile::tempdir().unwrap();
        let app = script(
            dir.path(),
            "app",
            "echo '# nothing' > \"$BLAMEGRAPH_ALLOC_OUT\"",
        );
        let (r, data, warnings) = run(&[app], None, Some(Path::new("/nonexistent.so")));
        r.unwrap();
        assert!(data.alloc_count.is_none());
        assert!(
            warnings[0].starts_with("allocation metric unavailable: no allocations were recorded"),
            "{warnings:?}"
        );
    }
}
