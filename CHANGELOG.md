# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Allocation coverage: the program is inspected before the allocation run, and a verdict note
  says `allocation metric unavailable` or `partial`, with the reason and the fix, for Go,
  static glibc and musl, dynamic musl and programs with an embedded allocator. The metric is
  left out instead of recorded as zeros.
- The shim hooks `reallocarray`, `posix_memalign`, `aligned_alloc`, `memalign`, `valloc`,
  `pvalloc` and the prefixed entry points of jemalloc (`je_*`, `_rjem_*`), mimalloc (`mi_*`)
  and tcmalloc (`tc_*`); it uses a lock-free table, survives `fork` and `exec` and no longer
  loses or double-counts allocations in threaded and forking programs.
- `blamegraph-alloc`: a `#[global_allocator]` wrapper for static and musl Rust programs, and
  `c/blamegraph_alloc.c` for static C and C++ programs.
- `--alloc-profile FILE` (`BLAMEGRAPH_ALLOC_PROFILE`): read the allocation metric from a pprof
  profile (Go `allocs`, gzip or raw) or from the shim's text format.
- Frames in allocation reports are named from the executable's symbol table and Rust symbols
  are demangled, so function names agree between builds.
- `notes` in `verdict.json`, shown in the Markdown report and the terminal output.

- `run`, `compare`, `report` and `gate` commands with the exit codes 0 pass, 1 regression,
  2 usage, 3 environment, 4 inconclusive.
- Statistics: Mann-Whitney U (exact, permutation and normal approximation),
  Hodges-Lehmann shift, seeded bootstrap interval, Benjamini-Hochberg correction and
  practical thresholds per metric.
- Metrics: CPU time (self and inclusive) from `perf`, allocation counts and bytes through an
  `LD_PRELOAD` shim, futex-based lock contention, latency percentiles with HdrHistogram.
- Reports: Markdown pull-request comment, JSON, SARIF and a differential flamegraph SVG.
- Composite GitHub Action, release and CI workflows, a Podman-based end-to-end suite.
