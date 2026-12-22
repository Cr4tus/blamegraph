//! Building one side (base or head) in its worktree, with a time limit, captured output and an
//! optional cache of built binaries.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::{CliError, io_error};
use crate::refs;

/// How to build, shared by both sides.
#[derive(Debug, Clone)]
pub struct BuildSpec {
    /// Shell command, run with `sh -c` in the work directory.
    pub command: String,
    /// Built executable, relative to the work directory or absolute.
    pub bin: String,
    /// Extra environment variables.
    pub env: BTreeMap<String, String>,
    /// Time limit.
    pub timeout: Duration,
    /// Cache directory (absolute), if any.
    pub cache_dir: Option<PathBuf>,
}

/// A side that is ready to run.
#[derive(Debug)]
pub struct Built {
    /// Path of the staged executable.
    pub bin: PathBuf,
    /// Whether the binary came from the cache instead of a build.
    pub cached: bool,
}

/// Number of log lines shown when a build fails.
const TAIL_LINES: usize = 60;

/// FNV-1a, a stable hash for cache keys (std's hashers are not stable across releases).
fn fnv1a(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain(std::iter::once(0)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

impl BuildSpec {
    /// Directory name in the cache for a commit: depends on everything that changes the binary.
    pub fn cache_key(&self, sha: &str) -> String {
        let env: Vec<String> = self.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let mut parts = vec![
            self.command.as_str(),
            self.bin.as_str(),
            std::env::consts::OS,
            std::env::consts::ARCH,
        ];
        parts.extend(env.iter().map(String::as_str));
        format!("{sha}-{:016x}", fnv1a(&parts))
    }
}

fn tail(log: &Path) -> String {
    let text = fs::read(log).map(|b| String::from_utf8_lossy(&b).into_owned());
    let text = text.unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let skip = lines.len().saturating_sub(TAIL_LINES);
    let mut out = String::new();
    if skip > 0 {
        out.push_str(&format!("... ({skip} earlier lines omitted)\n"));
    }
    out.push_str(&lines[skip..].join("\n"));
    out
}

/// Runs the build command in `cwd`; the output goes to `log`.
fn run_build(
    spec: &BuildSpec,
    cwd: &Path,
    side: &str,
    sha: &str,
    log: &Path,
) -> Result<(), CliError> {
    let out = File::create(log).map_err(|e| io_error("create", log, &e))?;
    let err = out
        .try_clone()
        .map_err(|e| io_error("duplicate", log, &e))?;
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(&spec.command)
        .current_dir(cwd)
        .envs(&spec.env)
        .env("BLAMEGRAPH_SIDE", side)
        .env("BLAMEGRAPH_REF_SHA", sha)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        // Own process group, so a timeout or Ctrl-C can kill the build and its children.
        .process_group(0);
    if let Some(c) = &spec.cache_dir {
        cmd.env("BLAMEGRAPH_CACHE_DIR", c);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| CliError::Env(format!("cannot start the {side} build: {e}")))?;
    let pid = child.id();
    refs::set_build_group(pid);
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > spec.timeout => {
                refs::kill_group(pid);
                let _ = child.wait();
                refs::set_build_group(0);
                return Err(CliError::Env(format!(
                    "the {side} build ({sha}) exceeded the {}s limit and was killed \
                     (raise it with --build-timeout). Last output:\n{}",
                    spec.timeout.as_secs(),
                    tail(log)
                )));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                refs::kill_group(pid);
                refs::set_build_group(0);
                return Err(CliError::Env(format!("waiting for the {side} build: {e}")));
            }
        }
    };
    refs::set_build_group(0);
    if status.success() {
        Ok(())
    } else {
        Err(CliError::Env(format!(
            "the {side} build ({sha}) failed with {status}. Command: {}\nLast output:\n{}",
            spec.command,
            tail(log)
        )))
    }
}

/// Builds (or fetches from the cache) the executable of one side and copies it to
/// `<stage>/<side>/`. The copy outlives the worktree and does not change when the next build
/// overwrites the original.
pub fn build_side(
    spec: &BuildSpec,
    side: &str,
    sha: &str,
    workdir: &Path,
    stage: &Path,
) -> Result<Built, CliError> {
    let file_name = Path::new(&spec.bin)
        .file_name()
        .ok_or_else(|| CliError::Usage(format!("--bin `{}` has no file name", spec.bin)))?;
    let staged_dir = stage.join(side);
    fs::create_dir_all(&staged_dir).map_err(|e| io_error("create", &staged_dir, &e))?;
    let staged = staged_dir.join(file_name);
    let cached = spec
        .cache_dir
        .as_ref()
        .map(|c| c.join(spec.cache_key(sha)).join(file_name));
    if let Some(c) = cached.as_ref().filter(|c| c.is_file()) {
        fs::copy(c, &staged).map_err(|e| io_error("copy", c, &e))?;
        return Ok(Built {
            bin: staged,
            cached: true,
        });
    }
    if let Some(dir) = &spec.cache_dir {
        fs::create_dir_all(dir).map_err(|e| io_error("create", dir, &e))?;
    }
    let log = stage.join(format!("{side}-build.log"));
    run_build(spec, workdir, side, sha, &log)?;
    let built = if Path::new(&spec.bin).is_absolute() {
        PathBuf::from(&spec.bin)
    } else {
        workdir.join(&spec.bin)
    };
    if !built.is_file() {
        return Err(CliError::Usage(format!(
            "the {side} build succeeded but produced no file at {} (--bin is relative to the \
             work directory). Build output:\n{}",
            built.display(),
            tail(&log)
        )));
    }
    fs::copy(&built, &staged).map_err(|e| io_error("copy", &built, &e))?;
    if let Some(c) = cached {
        // Write next to the target and rename, so a concurrent run never sees half a file.
        if let Some(dir) = c.parent() {
            let tmp = dir.join(format!(".tmp-{}", std::process::id()));
            let stored = fs::create_dir_all(dir)
                .and_then(|()| fs::copy(&built, &tmp))
                .and_then(|_| fs::rename(&tmp, &c));
            if stored.is_err() {
                let _ = fs::remove_file(&tmp);
            }
        }
    }
    Ok(Built {
        bin: staged,
        cached: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(command: &str, bin: &str) -> BuildSpec {
        BuildSpec {
            command: command.into(),
            bin: bin.into(),
            env: BTreeMap::new(),
            timeout: Duration::from_secs(30),
            cache_dir: None,
        }
    }

    #[test]
    fn builds_and_stages_the_binary() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let sp = spec(
            "printf '#!/bin/sh\\necho hi\\n' > app && chmod +x app",
            "app",
        );
        let b = build_side(&sp, "head", "abc", w.path(), s.path()).unwrap();
        assert!(!b.cached);
        assert!(b.bin.starts_with(s.path()) && b.bin.is_file());
    }

    #[test]
    fn failure_shows_the_output_tail() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let sp = spec("echo compiling; echo 'error: boom' >&2; exit 7", "app");
        let e = build_side(&sp, "base", "abc", w.path(), s.path()).unwrap_err();
        let m = e.to_string();
        assert_eq!(e.exit_code(), 3);
        assert!(m.contains("base build") && m.contains("error: boom"), "{m}");
        assert!(m.contains("compiling"), "{m}");
    }

    #[test]
    fn long_output_is_truncated_to_the_tail() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let sp = spec("seq 1 500; exit 1", "app");
        let m = build_side(&sp, "head", "abc", w.path(), s.path())
            .unwrap_err()
            .to_string();
        assert!(
            m.contains("earlier lines omitted") && m.contains("500"),
            "{m}"
        );
        assert!(!m.contains("\n10\n"), "{m}");
    }

    #[test]
    fn timeout_kills_the_build() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let mut sp = spec("echo started; sleep 30", "app");
        sp.timeout = Duration::from_millis(300);
        let t = Instant::now();
        let m = build_side(&sp, "head", "abc", w.path(), s.path())
            .unwrap_err()
            .to_string();
        assert!(t.elapsed() < Duration::from_secs(10));
        assert!(m.contains("exceeded") && m.contains("started"), "{m}");
    }

    #[test]
    fn missing_binary_is_a_usage_error() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let e =
            build_side(&spec("true", "nope/app"), "head", "abc", w.path(), s.path()).unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(e.to_string().contains("produced no file"));
    }

    #[test]
    fn env_and_cache_dir_reach_the_recipe() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let c = tempfile::tempdir().unwrap();
        let mut sp = spec(
            "echo \"$GREETING $BLAMEGRAPH_SIDE $BLAMEGRAPH_REF_SHA $BLAMEGRAPH_CACHE_DIR\" > app",
            "app",
        );
        sp.env.insert("GREETING".into(), "hello".into());
        sp.cache_dir = Some(c.path().to_path_buf());
        let b = build_side(&sp, "base", "deadbeef", w.path(), s.path()).unwrap();
        let text = fs::read_to_string(b.bin).unwrap();
        assert!(text.starts_with("hello base deadbeef "), "{text}");
        assert!(text.contains(&c.path().display().to_string()), "{text}");
    }

    #[test]
    fn cache_hit_skips_the_build_and_key_depends_on_inputs() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let c = tempfile::tempdir().unwrap();
        let counter = w.path().join("count");
        let mut sp = spec(
            &format!("echo x >> {}; echo bin > app", counter.display()),
            "app",
        );
        sp.cache_dir = Some(c.path().to_path_buf());
        assert!(
            !build_side(&sp, "head", "aaa", w.path(), s.path())
                .unwrap()
                .cached
        );
        let again = build_side(&sp, "head", "aaa", w.path(), s.path()).unwrap();
        assert!(again.cached);
        assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 1);
        // Another commit, another command, another env: all miss.
        assert!(
            !build_side(&sp, "head", "bbb", w.path(), s.path())
                .unwrap()
                .cached
        );
        let mut other = sp.clone();
        other.command.push_str("; true");
        assert_ne!(sp.cache_key("aaa"), other.cache_key("aaa"));
        other = sp.clone();
        other.env.insert("A".into(), "1".into());
        assert_ne!(sp.cache_key("aaa"), other.cache_key("aaa"));
    }

    #[test]
    fn failed_builds_are_not_cached() {
        let w = tempfile::tempdir().unwrap();
        let s = tempfile::tempdir().unwrap();
        let c = tempfile::tempdir().unwrap();
        let mut sp = spec("echo bin > app; exit 1", "app");
        sp.cache_dir = Some(c.path().to_path_buf());
        assert!(build_side(&sp, "head", "aaa", w.path(), s.path()).is_err());
        assert!(!c.path().join(sp.cache_key("aaa")).exists());
    }
}
