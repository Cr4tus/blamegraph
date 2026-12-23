# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.1] - 2026-12-24

### Added

- `blamegraph completions <shell>` prints a completion script for bash, zsh, fish, elvish or
  PowerShell.
- `docs/case-studies.md` replays two upstream performance commits (aho-corasick and itoa) in
  both directions, with the command lines and the caveats.

### Changed

- The bootstrap confidence interval takes the median with a selection instead of a full sort.
  Results are identical. A run where 2000 functions regress, with 10 runs per side, goes from
  1.91 s to 0.99 s; runs with few regressions were already fast.

### Fixed

- A folded-stack line such as `  #a 1`, a comment with leading spaces, was read as a stack and
  written back as a comment. It is now skipped as a comment.

### Security

- A line break or control character in a function or library name can no longer forge lines in
  the allocation report written by the shim.
- Scratch directories are created with mode 0700 and never follow an existing link.
- The GitHub Action checks its `version` input and verifies the build provenance of the
  downloaded archive when `gh` is available, and prints a warning when it is not.

## [0.1.0] - 2026-12-23

First release.

<!-- Set the date above to the tag date when releasing. -->

### Added

- Culprits that are library functions (Rust and C++ standard library, glibc) are moved to the
  nearest caller in the program's own code, with the library functions listed as `via`. The
  caller's values include the library time below it.
- An `[unknown]` innermost frame under a complete call chain, typical of libc internals and the
  prebuilt Rust standard library, no longer lowers the stack-quality grade; up to 50% of such
  samples only add a note. Rust programs no longer get a stack warning for it.
- Long generic argument lists in function names are shortened to `<…>` in the Markdown report,
  the terminal output and SARIF messages; `verdict.json` keeps the full names.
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
- Ref flow: `gate` and `run` accept `--base-ref`, `--head-ref`, `--build`, `--bin`, program
  arguments, `--env`, `--workdir`, `--cache-dir` and `--build-timeout`, and the same keys in a
  `[build]` table. Both refs are built in temporary git worktrees, with a build time limit, the
  tail of the output on failure, a binary cache, a clear error for shallow clones, and cleanup on
  failure and on Ctrl-C or SIGTERM (exit code 130). `run` with `--head-ref` alone records a
  baseline.
- Action inputs `base-ref`, `head-ref`, `build-cmd`, `bin`, `args`, `workdir`, `env`,
  `cache-dir`, `build-timeout`, `mode` (`gate` or `record-baseline`) and `artifact-name`; the base
  defaults to the pull request base commit. No comment is attempted for fork pull requests.
- Example workflows for fork-safe commenting (`perf-fork-safe.yml` with `perf-comment.yml`) and
  for baseline artifacts, and tested build recipes for cargo, make, cmake and Go
  (`docs/ci-recipes.md`, `examples/recipes/run.sh`).
- `blamegraph doctor [--binary PATH]`: checks perf, `perf_event_paranoid`, the `cpu-clock`,
  `cycles`, `instructions` and futex events, valgrind, and a binary's symbols, debug info,
  unwind tables and frame pointers, with the fix for each problem.
- Call-stack quality check: samples that are one frame deep, start in `[unknown]` or are cut
  off before `main` are counted; poor stacks add a warning with the exact fix and turn a
  pass into an inconclusive result (`[quality]` in the configuration).
- `run.call_graph = "auto"` (switches to DWARF when frame-pointer stacks are unusable) and
  `run.dwarf_stack_bytes`.
- `instructions` metric, per function, from the perf hardware counter or from valgrind
  callgrind (`run.instructions_source`), and a deterministic comparison rule for callgrind
  counts (complete group separation, relative threshold, noise floor) that needs 3 runs per
  side. valgrind is added to the container image.
- `testbed` scenario `ir:<percent>` with a fixed-size workload and a small injected regression.
- Composite GitHub Action, release and CI workflows, a Podman-based end-to-end suite.
- A calibration workflow and the `tools/calibrate` aggregator, which measure the false-positive rate and detection power on GitHub-hosted runners; the first results are in `docs/calibration.md`.
