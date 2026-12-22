//! On-disk layout of result directories.
//!
//! ```text
//! <out>/meta.json
//! <out>/base/run-0001/{run.json,cpu.folded,alloc_count.folded,alloc_bytes.folded,lock.folded,latency.txt}
//! <out>/head/run-0001/...
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use blamegraph_core::folded::Folded;
use blamegraph_core::model::{InstrProfile, RunData, parse_latencies};
use serde::{Deserialize, Serialize};

use crate::error::{CliError, io_error};

/// Which version a directory holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The reference version.
    Base,
    /// The version under test.
    Head,
}

impl Side {
    /// Directory name.
    pub fn dir(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Head => "head",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct RunJson {
    wall_secs: f64,
    sample_hz: f64,
}

/// Information about how a result directory was produced.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    /// Format version.
    pub format: u32,
    /// Base command, absent in baseline mode.
    pub base_cmd: Option<String>,
    /// Head command.
    pub head_cmd: String,
    /// Runs per side.
    pub runs: usize,
    /// Metrics collected.
    pub metrics: Vec<String>,
    /// Warnings produced while collecting.
    pub warnings: Vec<String>,
}

/// Run directory name for the n-th run (1-based).
pub fn run_dir_name(n: usize) -> String {
    format!("run-{n:04}")
}

fn write(path: &Path, text: &str) -> Result<(), CliError> {
    fs::write(path, text).map_err(|e| io_error("write", path, &e))
}

/// Writes one run into `dir`, creating it.
pub fn write_run(dir: &Path, run: &RunData) -> Result<(), CliError> {
    fs::create_dir_all(dir).map_err(|e| io_error("create", dir, &e))?;
    let rj = RunJson {
        wall_secs: run.wall_secs,
        sample_hz: run.sample_hz,
    };
    write(
        &dir.join("run.json"),
        &serde_json::to_string(&rj).unwrap_or_default(),
    )?;
    let files = [
        ("cpu.folded", &run.cpu),
        ("alloc_count.folded", &run.alloc_count),
        ("alloc_bytes.folded", &run.alloc_bytes),
        ("lock.folded", &run.lock),
    ];
    for (name, f) in files {
        if let Some(f) = f {
            write(&dir.join(name), &f.to_text())?;
        }
    }
    if let Some(p) = &run.instr {
        write(&dir.join("instructions.tsv"), &instr_to_text(p))?;
    }
    if let Some(l) = &run.latencies_ms {
        let text: String = l.iter().map(|v| format!("{v}\n")).collect();
        write(&dir.join("latency.txt"), &text)?;
    }
    Ok(())
}

fn read_opt(path: &Path) -> Result<Option<String>, CliError> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error("read", path, &e)),
    }
}

fn read_folded(path: &Path) -> Result<Option<Folded>, CliError> {
    match read_opt(path)? {
        Some(t) => Folded::parse(&t)
            .map(Some)
            .map_err(|e| CliError::Usage(format!("{}: {e}", path.display()))),
        None => Ok(None),
    }
}

/// Reads one run directory.
pub fn read_run(dir: &Path) -> Result<RunData, CliError> {
    let rj_path = dir.join("run.json");
    let text = read_opt(&rj_path)?.ok_or_else(|| {
        CliError::Usage(format!(
            "{} is not a run directory (no run.json)",
            dir.display()
        ))
    })?;
    let rj: RunJson = serde_json::from_str(&text)
        .map_err(|e| CliError::Usage(format!("{}: {e}", rj_path.display())))?;
    let latencies_ms =
        match read_opt(&dir.join("latency.txt"))? {
            Some(t) => Some(parse_latencies(&t).map_err(|e| {
                CliError::Usage(format!("{}: {e}", dir.join("latency.txt").display()))
            })?),
            None => None,
        };
    Ok(RunData {
        wall_secs: rj.wall_secs,
        sample_hz: rj.sample_hz,
        cpu: read_folded(&dir.join("cpu.folded"))?,
        alloc_count: read_folded(&dir.join("alloc_count.folded"))?,
        alloc_bytes: read_folded(&dir.join("alloc_bytes.folded"))?,
        lock: read_folded(&dir.join("lock.folded"))?,
        latencies_ms,
        instr: match read_opt(&dir.join("instructions.tsv"))? {
            Some(t) => Some(instr_from_text(&t).map_err(|e| {
                CliError::Usage(format!("{}: {e}", dir.join("instructions.tsv").display()))
            })?),
            None => None,
        },
    })
}

/// `function<TAB>self<TAB>inclusive` per line.
fn instr_to_text(p: &InstrProfile) -> String {
    let mut out = String::new();
    for (f, inc) in &p.inclusive_ir {
        let own = p.self_ir.get(f).copied().unwrap_or(0.0);
        out.push_str(&format!("{f}\t{own}\t{inc}\n"));
    }
    out
}

fn instr_from_text(text: &str) -> Result<InstrProfile, String> {
    let mut p = InstrProfile::default();
    for (i, line) in text.lines().enumerate() {
        let bad = || format!("line {}: expected `function<TAB>self<TAB>inclusive`", i + 1);
        let mut it = line.rsplitn(3, '\t');
        let inc: f64 = it.next().and_then(|v| v.parse().ok()).ok_or_else(bad)?;
        let own: f64 = it.next().and_then(|v| v.parse().ok()).ok_or_else(bad)?;
        let name = it.next().ok_or_else(bad)?;
        if own > 0.0 {
            p.self_ir.insert(name.to_owned(), own);
        }
        p.inclusive_ir.insert(name.to_owned(), inc);
    }
    Ok(p)
}

fn run_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("run-"))
        })
        .collect();
    v.sort();
    v
}

/// Reads all runs of one side. `dir` is either a directory of `run-*` directories or a
/// result directory with a `base` or `head` subdirectory; `role` picks the subdirectory and
/// falls back to the other one when `fallback` is set (baseline mode).
pub fn read_side(dir: &Path, role: Side, fallback: bool) -> Result<Vec<RunData>, CliError> {
    if !dir.is_dir() {
        return Err(CliError::Usage(format!(
            "{} is not a directory",
            dir.display()
        )));
    }
    let mut candidates = vec![dir.to_path_buf(), dir.join(role.dir())];
    if fallback {
        candidates.push(dir.join(if role == Side::Base { "head" } else { "base" }));
    }
    for c in candidates {
        let runs = run_dirs(&c);
        if !runs.is_empty() {
            return runs.iter().map(|r| read_run(r)).collect();
        }
    }
    Err(CliError::Usage(format!(
        "no run-* directories found in {} (or its {}/ subdirectory); was it produced by `blamegraph run`?",
        dir.display(),
        role.dir()
    )))
}

/// Reads `meta.json` if it exists and parses.
pub fn read_meta(dir: &Path) -> Option<Meta> {
    let text = fs::read_to_string(dir.join("meta.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes `meta.json`.
pub fn write_meta(out: &Path, meta: &Meta) -> Result<(), CliError> {
    fs::create_dir_all(out).map_err(|e| io_error("create", out, &e))?;
    write(
        &out.join("meta.json"),
        &serde_json::to_string_pretty(meta).unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn instruction_profiles_round_trip() {
        let mut p = InstrProfile::default();
        p.self_ir.insert("a::b".into(), 1234.0);
        p.inclusive_ir.insert("a::b".into(), 5000.0);
        p.inclusive_ir.insert("main".into(), 5100.0);
        let back = instr_from_text(&instr_to_text(&p)).unwrap();
        assert_eq!(back, p);
        assert!(instr_from_text("a\tx\t1\n").is_err());
        assert!(instr_from_text("a\n").is_err());
    }

    use super::*;

    fn run() -> RunData {
        RunData {
            wall_secs: 1.5,
            sample_hz: 999.0,
            cpu: Some(Folded::parse("main;a 5\n").unwrap()),
            alloc_count: Some(Folded::parse("main;a 2\n").unwrap()),
            alloc_bytes: Some(Folded::parse("main;a 2048\n").unwrap()),
            lock: Some(Folded::new()),
            latencies_ms: Some(vec![1.0, 2.5]),
            instr: Some(InstrProfile {
                self_ir: [("a".to_owned(), 7.0)].into(),
                inclusive_ir: [("a".to_owned(), 7.0), ("main".to_owned(), 9.0)].into(),
            }),
        }
    }

    #[test]
    fn run_round_trips() {
        let t = tempfile::tempdir().unwrap();
        write_run(&t.path().join("run-0001"), &run()).unwrap();
        let back = read_run(&t.path().join("run-0001")).unwrap();
        assert_eq!(back.wall_secs, 1.5);
        assert_eq!(back.cpu, run().cpu);
        assert_eq!(back.alloc_bytes, run().alloc_bytes);
        assert_eq!(back.latencies_ms, run().latencies_ms);
        assert!(back.lock.unwrap().is_empty());
    }

    #[test]
    fn read_side_finds_runs_in_result_dir_and_falls_back() {
        let t = tempfile::tempdir().unwrap();
        for i in 1..=3 {
            write_run(&t.path().join("head").join(run_dir_name(i)), &run()).unwrap();
        }
        assert_eq!(read_side(t.path(), Side::Head, false).unwrap().len(), 3);
        assert_eq!(
            read_side(&t.path().join("head"), Side::Base, false)
                .unwrap()
                .len(),
            3
        );
        assert!(read_side(t.path(), Side::Base, false).is_err());
        assert_eq!(read_side(t.path(), Side::Base, true).unwrap().len(), 3);
    }

    #[test]
    fn errors_are_usage_errors() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(
            read_side(&t.path().join("missing"), Side::Base, false)
                .unwrap_err()
                .exit_code(),
            2
        );
        assert_eq!(
            read_side(t.path(), Side::Base, false)
                .unwrap_err()
                .exit_code(),
            2
        );
        let bad = t.path().join("run-0001");
        fs::create_dir_all(&bad).unwrap();
        assert!(read_run(&bad).is_err());
        fs::write(bad.join("run.json"), "{\"wall_secs\":1,\"sample_hz\":1}").unwrap();
        fs::write(bad.join("cpu.folded"), "garbage\n").unwrap();
        assert!(
            read_run(&bad)
                .unwrap_err()
                .to_string()
                .contains("cpu.folded")
        );
    }
}
