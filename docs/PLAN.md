# Plan

Milestones, in order. Each ends with fmt, clippy, tests and a commit.

1. Core: data model, statistics, analysis, reports, change mapping (`blamegraph-core`).
2. CLI: `perf` runner behind a trait, `run`, `compare`, `report`, `gate`, exit codes.
3. Shim: `LD_PRELOAD` allocation counter (`blamegraph-shim`).
4. Testbed with injected regressions, integration tests and gated end-to-end tests.
5. Action, CI workflows, docs, examples.
6. Release preparation: package metadata, `cargo package`, changelog.

Risks:

- Development happens on macOS; `perf`, `LD_PRELOAD` and the end-to-end suite need Linux and
  Podman. Anything Linux-only is gated and reported as not verified when it could not run.
- Few runs mean low power. The tool reports "inconclusive" instead of guessing.
- Sampling profiles are noisy for short programs; documented in the limitations.
