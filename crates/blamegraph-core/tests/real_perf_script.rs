//! The fixture is the output of `perf script --no-inline` for
//! `perf record -e cpu-clock:u --call-graph fp -- testbed cpu head`, captured on Linux aarch64
//! (perf 6.1, Debian bookworm, in the e2e container). Samples were subsampled by function
//! (30 in `hot_loop`, 6 in `io_sim`, 4 in `parse`); the lines themselves are untouched.

use blamegraph_core::perfscript::{ScriptOptions, parse_perf_script};

const REAL: &str = include_str!("fixtures/perf-script-cpu-clock.txt");
const ROOT: &str = "_start;__libc_start_main;[unknown];main;std::rt::lang_start_internal;\
std::rt::lang_start::<()>::{closure#0};std::sys::backtrace::__rust_begin_short_backtrace::<fn(), ()>;\
testbed::main";

#[test]
fn real_cpu_clock_output_folds_to_the_expected_stacks() {
    let f = parse_perf_script(REAL, ScriptOptions::default());
    assert_eq!(f.total(), 40);
    let text = f.to_text();
    for (leaf, n) in [("hot_loop", 30), ("io_sim", 6), ("parse", 4)] {
        let line = format!("{ROOT};testbed::{leaf} {n}");
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in:\n{text}"
        );
    }
}

#[test]
fn real_output_with_comm_prefix() {
    let f = parse_perf_script(
        REAL,
        ScriptOptions {
            include_comm: true,
            ..Default::default()
        },
    );
    assert!(
        f.to_text()
            .lines()
            .all(|l| l.starts_with("testbed;_start;"))
    );
}
