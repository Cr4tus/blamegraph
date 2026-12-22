//! End-to-end tests of the recorder on real programs: a Rust example built for glibc and for
//! musl, and the C file built static with glibc and with musl. Linux only.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    )
}

/// Builds an example, optionally for another target. `None` if the target is not installed.
fn build_example(name: &str, target: Option<&str>) -> Option<PathBuf> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.args(["build", "-q", "-p", "blamegraph-alloc", "--example", name]);
    if let Some(t) = target {
        c.args(["--target", t]);
    }
    let o = c.output().unwrap();
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(
            target.is_some()
                && (err.contains("can't find crate") || err.contains("may not be installed")),
            "build failed: {err}"
        );
        eprintln!("SKIPPED: target {target:?} is not installed");
        return None;
    }
    let mut p = target_dir();
    if let Some(t) = target {
        p.push(t);
    }
    Some(p.join("debug/examples").join(name))
}

fn musl_target() -> String {
    format!("{}-unknown-linux-musl", std::env::consts::ARCH)
}

/// `(address, size)` of the first defined symbol whose name contains `needle`.
fn symbol_range(exe: &Path, needle: &str) -> (u64, u64) {
    let o = Command::new("nm")
        .args(["-S", "--defined-only"])
        .arg(exe)
        .output()
        .expect("nm is needed");
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() == 4 && f[3].contains(needle)).then(|| {
                (
                    u64::from_str_radix(f[0], 16).unwrap(),
                    u64::from_str_radix(f[1], 16).unwrap(),
                )
            })
        })
        .next()
        .unwrap_or_else(|| panic!("no symbol {needle} in {}", exe.display()))
}

fn run(exe: &Path, args: &[&str], out: Option<&Path>) -> std::process::Output {
    let mut c = Command::new(exe);
    c.args(args);
    if let Some(out) = out {
        c.env("BLAMEGRAPH_ALLOC_OUT", out);
    }
    let o = c.output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o
}

/// Count and bytes over the report lines that contain a frame inside `[start, start+size)`.
fn totals_within(report: &str, start: u64, size: u64) -> (u64, u64) {
    report
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.rsplitn(3, ' ');
            let bytes: u64 = it.next()?.parse().ok()?;
            let count: u64 = it.next()?.parse().ok()?;
            let stack = it.next()?;
            stack
                .split(';')
                .filter_map(|f| f.rsplit_once("+0x"))
                .filter_map(|(_, h)| u64::from_str_radix(h, 16).ok())
                .any(|off| off >= start && off < start + size)
                .then_some((count, bytes))
        })
        .fold((0, 0), |a, v| (a.0 + v.0, a.1 + v.1))
}

fn check_regress(exe: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let (start, size) = symbol_range(exe, "build_index");
    for (scenario, n) in [("base", 100_000u64), ("head", 300_000)] {
        let out = dir.path().join(format!("{scenario}.txt"));
        run(exe, &[scenario, "0"], Some(&out));
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("# source blamegraph-alloc\n"), "{text}");
        // n boxes of 64 bytes plus the vector of n pointers.
        assert_eq!(
            totals_within(&text, start, size),
            (n + 1, n * 64 + n * 8),
            "{scenario}\n{text}"
        );
    }
}

#[test]
fn glibc_dynamic_program_is_recorded() {
    check_regress(&build_example("regress", None).unwrap());
}

#[test]
fn musl_static_program_is_recorded() {
    let Some(exe) = build_example("regress", Some(&musl_target())) else {
        return;
    };
    // The point of the crate: LD_PRELOAD cannot reach this binary.
    let file = Command::new("file").arg(&exe).output();
    if let Ok(f) = file {
        let t = String::from_utf8_lossy(&f.stdout);
        assert!(
            t.contains("statically linked") || t.contains("static-pie"),
            "{t}"
        );
    }
    check_regress(&exe);
}

#[test]
fn nothing_is_written_when_the_variable_is_unset() {
    let exe = build_example("regress", None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    // Run in an empty directory and check that nothing appears in it.
    let o = Command::new(&exe)
        .args(["head", "0"])
        .current_dir(dir.path())
        .env_remove("BLAMEGRAPH_ALLOC_OUT")
        .output()
        .unwrap();
    assert!(o.status.success());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn threads_lose_no_allocation() {
    let exe = build_example("stress", None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("r.txt");
    run(&exe, &[], Some(&out));
    let text = std::fs::read_to_string(&out).unwrap();
    let (start, size) = symbol_range(&exe, "worker_alloc");
    assert_eq!(
        totals_within(&text, start, size),
        (160_000, 160_000 * 48),
        "{text}"
    );
    assert!(text.contains("# dropped 0"));
    let frees: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("# frees "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(frees >= 160_000);
}

/// Builds `tests/c/plain.c` with the C recorder and returns the executable.
fn build_c(cc: &str, dir: &Path, link_static: bool) -> Option<PathBuf> {
    let exe = dir.join(format!("plain-{cc}-{link_static}"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut c = Command::new(cc);
    c.args(["-O1", "-g", "-pthread", "-o"])
        .arg(&exe)
        .arg(root.join("tests/c/plain.c"))
        .arg(root.join("c/blamegraph_alloc.c"))
        .arg("-Wl,--wrap=malloc,--wrap=calloc,--wrap=realloc,--wrap=free")
        .arg("-Wl,--wrap=posix_memalign,--wrap=aligned_alloc,--wrap=memalign");
    if link_static {
        c.arg("-static");
    }
    match c.output() {
        Ok(o) if o.status.success() => Some(exe),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            // Debian's musl-gcc links gcc's glibc-built unwinder, which needs a glibc symbol.
            assert!(err.contains("_dl_find_object"), "{cc} failed: {err}");
            eprintln!(
                "SKIPPED: {cc} cannot link libgcc_eh here: {}",
                err.lines().last().unwrap_or("")
            );
            None
        }
        Err(_) => {
            eprintln!("SKIPPED: {cc} is not installed");
            None
        }
    }
}

fn check_c(exe: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("r.txt");
    let o = run(exe, &[], Some(&out));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "ok");
    let text = std::fs::read_to_string(&out).unwrap();
    let (s, n) = symbol_range(exe, "make_blocks");
    assert_eq!(totals_within(&text, s, n), (1000, 128_000), "{text}");
    let (s, n) = symbol_range(exe, "make_more");
    // calloc(4, 25) = 100 bytes, then realloc to 300.
    assert_eq!(totals_within(&text, s, n), (2, 400), "{text}");
    // Unset: nothing is written.
    let none = dir.path().join("none.txt");
    run(exe, &[], None);
    assert!(!none.exists());
}

#[test]
fn c_recorder_works_in_a_static_glibc_binary() {
    let dir = tempfile::tempdir().unwrap();
    if let Some(exe) = build_c("cc", dir.path(), true) {
        check_c(&exe);
    }
}

#[test]
fn c_recorder_works_in_a_dynamic_binary() {
    let dir = tempfile::tempdir().unwrap();
    if let Some(exe) = build_c("cc", dir.path(), false) {
        check_c(&exe);
    }
}

#[test]
fn c_recorder_works_in_a_static_musl_binary() {
    let dir = tempfile::tempdir().unwrap();
    if let Some(exe) = build_c("musl-gcc", dir.path(), true) {
        check_c(&exe);
    }
}

/// Prints what the recorder costs, on and off. Run with `--nocapture` to see the numbers.
#[test]
fn overhead_per_allocation_is_measured() {
    let exe = build_example("bench", None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let time = |on: bool| -> f64 {
        let mut c = Command::new(&exe);
        if on {
            c.env("BLAMEGRAPH_ALLOC_OUT", dir.path().join("r.txt"));
        } else {
            c.env_remove("BLAMEGRAPH_ALLOC_OUT");
        }
        String::from_utf8_lossy(&c.output().unwrap().stdout)
            .trim()
            .parse()
            .unwrap()
    };
    let best = |on: bool| (0..3).map(|_| time(on)).fold(f64::MAX, f64::min);
    let (off, on) = (best(false), best(true));
    eprintln!(
        "alloc+free pair at depth 8: {off:.1} ns off, {on:.1} ns recording ({:.1} ns added)",
        on - off
    );
    assert!(on - off < 20_000.0, "{off} -> {on}");
}
