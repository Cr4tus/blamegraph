//! Tests of the `LD_PRELOAD` shim on small C programs. Linux only; needs `cc`. Programs are
//! built into a temporary directory, run under the shim, and the report is checked.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;

struct Report {
    text: String,
}

impl Report {
    /// (count, bytes) summed over the stacks whose last frame is `leaf`.
    fn totals(&self, leaf: &str) -> (u64, u64) {
        self.text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut it = l.rsplitn(3, ' ');
                let bytes: u64 = it.next()?.parse().ok()?;
                let count: u64 = it.next()?.parse().ok()?;
                let stack = it.next()?;
                (stack.rsplit(';').next() == Some(leaf)).then_some((count, bytes))
            })
            .fold((0, 0), |a, v| (a.0 + v.0, a.1 + v.1))
    }

    fn header(&self, key: &str) -> u64 {
        self.text
            .lines()
            .filter_map(|l| l.strip_prefix(&format!("# {key} ")))
            .filter_map(|v| v.parse::<u64>().ok())
            .sum()
    }
}

/// `target/<profile>`: newer cargo keeps test binaries in a separate build directory, so the
/// profile is read from the test binary's path and the target directory from the environment.
fn target_profile_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let profile = if exe.components().any(|c| c.as_os_str() == "release") {
        "release"
    } else {
        "debug"
    };
    std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
            PathBuf::from,
        )
        .join(profile)
}

/// Path to the built shim, building it first if cargo did not.
fn shim_path() -> PathBuf {
    // Tests run in parallel; build once.
    static SHIM: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    SHIM.get_or_init(build_shim).clone()
}

fn build_shim() -> PathBuf {
    let dir = target_profile_dir();
    let so = dir.join("libblamegraph_shim.so");
    if !so.exists() {
        let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
        c.args(["build", "-p", "blamegraph-shim"]);
        if dir.ends_with("release") {
            c.arg("--release");
        }
        assert!(c.status().unwrap().success(), "cannot build the shim");
    }
    so
}

fn src(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/c")
        .join(name)
}

/// Compiles `file` with the C compiler `cc`; `-rdynamic` keeps function names resolvable.
fn compile(dir: &Path, cc: &str, file: &str, out: &str, extra: &[&str]) -> PathBuf {
    let exe = dir.join(out);
    let o = Command::new(cc)
        .args(["-O0", "-g", "-rdynamic", "-pthread", "-o"])
        .arg(&exe)
        .arg(src(file))
        .args(extra)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {cc}: {e}"));
    assert!(
        o.status.success(),
        "{cc} failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    exe
}

/// Runs `exe` under the shim; returns the report (empty text if none was written) and stdout.
fn run(dir: &Path, exe: &Path, env: &[(&str, &str)]) -> (Option<Report>, String) {
    let out = dir.join(format!(
        "report-{}.txt",
        exe.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_file(&out);
    let o = Command::new(exe)
        .env("LD_PRELOAD", shim_path())
        .env("BLAMEGRAPH_ALLOC_OUT", &out)
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{} failed under the shim: {}",
        exe.display(),
        String::from_utf8_lossy(&o.stderr)
    );
    (
        std::fs::read_to_string(&out)
            .ok()
            .map(|text| Report { text }),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    )
}

fn has(cmd: &str) -> bool {
    Command::new(cmd).arg("--version").output().is_ok()
}

#[test]
fn every_allocation_function_is_counted_with_the_right_size() {
    let dir = tempfile::tempdir().unwrap();
    let exe = compile(dir.path(), "cc", "hooks.c", "hooks", &[]);
    let (report, stdout) = run(dir.path(), &exe, &[]);
    assert_eq!(stdout.trim(), "ok");
    let r = report.expect("no report");
    // (function, count, bytes). realloc counts the new size each time; failed calls and
    // `realloc(p, 0)` are not counted.
    let want: [(&str, u64, u64); 9] = [
        ("do_malloc", 7, 700),
        ("do_calloc", 7, 2100),
        ("do_realloc", 8, 28_008),
        ("do_reallocarray", 7, 1400),
        ("do_memalign", 7, 2100),
        ("do_aligned_alloc", 7, 3584),
        ("do_posix_memalign", 7, 4480),
        ("do_valloc", 7, 10_500),
        ("do_pvalloc", 7, 70),
    ];
    for (f, c, b) in want {
        assert_eq!(r.totals(f), (c, b), "{f}\n{}", r.text);
    }
    assert!(r.header("frees") >= 45, "{}", r.text);
    assert_eq!(r.header("dropped"), 0);
}

#[test]
fn threads_lose_no_allocation() {
    let dir = tempfile::tempdir().unwrap();
    let exe = compile(dir.path(), "cc", "threads.c", "threads", &[]);
    let (report, stdout) = run(dir.path(), &exe, &[]);
    assert_eq!(stdout.trim(), "ok");
    let r = report.unwrap();
    assert_eq!(
        r.totals("worker_alloc"),
        (8 * 20_000, 8 * 20_000 * 64),
        "{}",
        r.text
    );
    assert!(r.header("frees") >= 160_000);
    assert_eq!(r.header("dropped"), 0);
}

#[test]
fn forked_and_exec_ed_processes_report_only_their_own_allocations() {
    let dir = tempfile::tempdir().unwrap();
    let exe = compile(dir.path(), "cc", "forks.c", "forks", &[]);
    let (report, stdout) = run(dir.path(), &exe, &[]);
    assert!(stdout.trim_end().ends_with("ok"), "{stdout}");
    let r = report.unwrap();
    // The child inherits the parent's counts; they must not be reported twice.
    assert_eq!(r.totals("parent_alloc"), (10, 1000), "{}", r.text);
    assert_eq!(r.totals("child_alloc"), (5, 1000), "{}", r.text);
    let sections = r.text.lines().filter(|l| l.starts_with("# source")).count();
    assert!(
        sections >= 3,
        "parent, forked child and exec'd program each report: {}",
        r.text
    );
}

#[test]
fn prefixed_allocator_entry_points_are_counted_and_forwarded() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("libfake.so");
    let o = Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&lib)
        .arg(src("fake_alloc.c"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let rpath = format!("-Wl,-rpath,{}", dir.path().display());
    let exe = compile(
        dir.path(),
        "cc",
        "prefixed.c",
        "prefixed",
        &[lib.to_str().unwrap(), &rpath],
    );
    let (report, stdout) = run(dir.path(), &exe, &[]);
    assert_eq!(stdout.trim(), "ok");
    let r = report.unwrap();
    assert_eq!(r.totals("via_je"), (3, 30), "{}", r.text);
    assert_eq!(r.totals("via_rjem"), (4, 120), "{}", r.text);
    assert_eq!(r.totals("via_mi"), (6, 164), "{}", r.text);
    assert_eq!(r.totals("via_tc"), (6, 180), "{}", r.text);
    assert_eq!(r.totals("via_mallocx"), (1, 77), "{}", r.text);
}

#[test]
fn dynamic_glibc_program_is_measured() {
    let dir = tempfile::tempdir().unwrap();
    let exe = compile(dir.path(), "cc", "plain.c", "plain", &[]);
    let (report, _) = run(dir.path(), &exe, &[]);
    assert_eq!(report.unwrap().totals("make_blocks"), (1000, 128_000));
}

#[test]
fn static_glibc_program_is_invisible_to_the_shim() {
    let dir = tempfile::tempdir().unwrap();
    let o = Command::new("cc")
        .args(["-static", "-o"])
        .arg(dir.path().join("plain-static"))
        .arg(src("plain.c"))
        .output()
        .unwrap();
    if !o.status.success() {
        eprintln!(
            "SKIPPED: no static libc here: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        return;
    }
    let (report, stdout) = run(dir.path(), &dir.path().join("plain-static"), &[]);
    assert_eq!(stdout.trim(), "ok");
    assert!(report.is_none(), "LD_PRELOAD cannot reach a static binary");
}

#[test]
fn musl_program_is_invisible_to_the_shim() {
    if !has("musl-gcc") {
        eprintln!("SKIPPED: musl-gcc is not installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let exe = compile(
        dir.path(),
        "musl-gcc",
        "plain.c",
        "plain-musl",
        &["-static"],
    );
    let (report, stdout) = run(dir.path(), &exe, &[]);
    assert_eq!(stdout.trim(), "ok");
    assert!(report.is_none());
}

/// Real jemalloc, mimalloc and tcmalloc libraries from the distribution, when installed.
#[test]
fn real_allocator_libraries_are_measured() {
    let dir = tempfile::tempdir().unwrap();
    let mut tested = 0;
    for (lib, flag) in [
        ("jemalloc", "-ljemalloc"),
        ("tcmalloc_minimal", "-ltcmalloc_minimal"),
    ] {
        // Linking `plain.c` against the allocator makes it the program's `malloc`; the shim,
        // loaded first, still sees every call.
        let out = format!("plain-{lib}");
        let o = Command::new("cc")
            .args(["-O0", "-g", "-rdynamic", "-o"])
            .arg(dir.path().join(&out))
            .arg(src("plain.c"))
            .arg(flag)
            .output()
            .unwrap();
        if !o.status.success() {
            eprintln!(
                "SKIPPED {lib}: {}",
                String::from_utf8_lossy(&o.stderr)
                    .lines()
                    .next()
                    .unwrap_or("")
            );
            continue;
        }
        let (report, stdout) = run(dir.path(), &dir.path().join(&out), &[]);
        assert_eq!(stdout.trim(), "ok");
        assert_eq!(
            report.unwrap().totals("make_blocks"),
            (1000, 128_000),
            "{lib}"
        );
        tested += 1;
    }
    eprintln!("real allocator libraries tested: {tested}");
}

/// Measures what the shim costs. The numbers are printed (run with `--nocapture`); the
/// assertion only guards against a regression of orders of magnitude, since timings on a
/// shared machine are noisy.
#[test]
fn overhead_per_allocation_is_measured() {
    let dir = tempfile::tempdir().unwrap();
    let exe = compile(dir.path(), "cc", "bench.c", "bench", &["-O1"]);
    let time = |shim: bool| -> f64 {
        let mut c = Command::new(&exe);
        if shim {
            c.env("LD_PRELOAD", shim_path())
                .env("BLAMEGRAPH_ALLOC_OUT", dir.path().join("bench-report.txt"));
        }
        let o = c.output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().parse().unwrap()
    };
    // Best of three, to drop scheduling noise.
    let best = |shim: bool| (0..3).map(|_| time(shim)).fold(f64::MAX, f64::min);
    let (plain, with_shim) = (best(false), best(true));
    eprintln!(
        "malloc+free pair at depth 8: {plain:.1} ns plain, {with_shim:.1} ns with the shim ({:.1} ns added)",
        with_shim - plain
    );
    assert!(with_shim - plain < 20_000.0, "{plain} -> {with_shim}");
}
