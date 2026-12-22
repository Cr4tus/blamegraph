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
- Composite GitHub Action, release and CI workflows, a Podman-based end-to-end suite.
