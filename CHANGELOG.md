# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `run`, `compare`, `report` and `gate` commands with the exit codes 0 pass, 1 regression,
  2 usage, 3 environment, 4 inconclusive.
- Statistics: Mann-Whitney U (exact, permutation and normal approximation),
  Hodges-Lehmann shift, seeded bootstrap interval, Benjamini-Hochberg correction and
  practical thresholds per metric.
- Metrics: CPU time (self and inclusive) from `perf`, allocation counts and bytes through an
  `LD_PRELOAD` shim, futex-based lock contention, latency percentiles with HdrHistogram.
- Reports: Markdown pull-request comment, JSON, SARIF and a differential flamegraph SVG.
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
