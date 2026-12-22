# Contributing

Thanks for helping. This is a small project; a short issue before a large change saves work.

## Setup

```sh
cargo test --workspace            # works on Linux and macOS; no perf needed
make check                        # fmt, clippy, tests, docs
make e2e                          # Linux only: builds a Podman image with perf and runs the real-perf suite
```

The minimum supported Rust version is 1.88. CI tests it.

## Guidelines

* Keep changes small and focused. One logical change per commit, and every commit builds and
  passes the tests. Use Conventional Commits (`feat: ...`, `fix: ...`, `docs: ...`).
* Statistics changes need a test with a reference value or a property test, and an update to
  `docs/statistics.md`.
* Parsers handle untrusted text: add a test for the malformed case, not only the good one.
* `blamegraph-core` has no I/O and `#![forbid(unsafe_code)]`. Only `blamegraph-shim` and the
  `testbed` may use `unsafe`, and every block needs a `SAFETY:` comment.
* New dependencies need a reason in the pull request.
* Snapshot tests use `insta`. Review changes with `cargo insta review` and explain them.

## Tests that need perf

Tests in `crates/blamegraph/tests/real_perf.rs` run only with `BLAMEGRAPH_E2E=1`. Without it
they print a skip notice and pass. The rest of the pipeline is tested against a fake `perf`
script, so most behaviour can be changed and checked without Linux.

## Continuous integration

Every pull request runs formatting, clippy with `-D warnings`, rustdoc with `-D warnings`, the
tests on stable Rust and on the minimum supported version, the core crate's tests on macOS,
coverage of `blamegraph-core`, `cargo deny`, `cargo audit` and a dependency review. The
`ci-ok` job summarises the required ones. The Linux end-to-end job and the dogfood gate are
advisory: they depend on the kernel and the noise of a shared runner. Pull requests from forks
do not run the end-to-end job. Workflow files pin every action to a commit SHA; Dependabot
proposes updates. The release steps are in [docs/release-process.md](docs/release-process.md).
