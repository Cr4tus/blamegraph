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
- Composite GitHub Action, release and CI workflows, a Podman-based end-to-end suite.
