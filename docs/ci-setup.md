# CI setup

## What blamegraph needs from the machine

* Linux and the `perf` tool (`linux-perf` on Debian, `linux-tools-generic` or
  `linux-tools-$(uname -r)` on Ubuntu).
* Permission to sample. The kernel setting `kernel.perf_event_paranoid` must allow it:
  `sudo sysctl kernel.perf_event_paranoid=1` is enough for user-space sampling of your own
  processes; `-1` also allows tracepoints (needed for the `lock` metric, together with a
  readable tracefs). Without this, blamegraph exits with code 3 and prints this advice.
* Programs built with symbols and a usable call-graph method. For `fp` (the default) build
  with frame pointers: Rust `-C force-frame-pointers=yes`, C and C++ `-fno-omit-frame-pointer`,
  and keep debug symbols (`-g`, or `debug = 1` in a Cargo profile). Otherwise set
  `call_graph = "dwarf"`, which is more expensive but needs no frame pointers.

## Noisy runners and deterministic counts

Shared runners have no hardware counters and noisy neighbours. For small regressions, collect
instruction counts with valgrind instead of sampling: install valgrind, set
`metrics = ["instructions"]`, `instructions_source = "callgrind"` and `runs = 3`. Use a short
workload, since callgrind is 20 to 50 times slower than native. See
[how-it-works.md](how-it-works.md#deterministic-mode-callgrind).

Run `blamegraph doctor --binary PATH` once on the runner to see which events work and
whether the binary has frame pointers and debug info.

## GitHub-hosted runners

`ubuntu-latest`, `ubuntu-22.04` and `ubuntu-24.04-arm` work: install perf, then
`sudo sysctl kernel.perf_event_paranoid=-1`. See `examples/workflows/pull-request.yml`. Only
software events (`cpu-clock`) exist on the x86_64 runners, and the futex tracepoint needed by
the `lock` metric is not available on any of them. In a measurement of identical binaries
(see [calibration.md](calibration.md)) 10 runs of CPU-bound programs gave no false alarm and no
inconclusive result, but real programs are noisier than that testbed. Expect "inconclusive"
(exit 4) when a program is noisy; that result is the tool declining to guess. For a gate that people trust, use a **dedicated** or self-hosted runner with a fixed
CPU frequency governor, no other jobs, and ideally pinned CPUs (`taskset`).

## Containers

`perf` needs `CAP_PERFMON` (kernel 5.8 and later) or `CAP_SYS_ADMIN`, and the host's
`perf_event_paranoid` applies inside the container. With Podman or Docker:

```sh
podman run --cap-add=PERFMON --cap-add=SYS_ADMIN --security-opt seccomp=unconfined ...
```

or `--privileged` for a throwaway CI container. The repository's `Containerfile` and
`make e2e` use `--security-opt seccomp=unconfined` only, as a non-root user, with
`perf_event_paranoid` at its default of 2; blamegraph then samples user space only. The default
Docker and Podman seccomp profiles block `perf_event_open`, hence `seccomp=unconfined`.

## Pull-request gate

One step builds the pull request's base and head and compares them:

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0          # the base commit must be present; a shallow clone is an error
- uses: Cr4tus/blamegraph@v0.1.1
  with:
    build-cmd: cargo build --release
    bin: target/release/myapp
    args: --bench
    runs: "15"
```

`base-ref` defaults to the pull request's base commit and `head-ref` to the checked-out commit;
both can be set. Recipes for other toolchains are in [ci-recipes.md](ci-recipes.md), the
mechanics (worktrees, build time limit, cache, cleanup) in [configuration.md](configuration.md).
To use a build cache, restore a directory with `actions/cache` and pass it as `cache-dir`.
Two ready-made binaries still work through `base-cmd` and `head-cmd`.

The action downloads the release binary and verifies its SHA-256, runs `blamegraph gate`, uploads
`diff.svg`, `verdict.json`, `report.md`, `report.sarif` (and `pr-number`) as an artifact, and
creates or updates one pull-request comment identified by the `<!-- blamegraph -->` marker. The
job needs `pull-requests: write`. The step fails on exit code 1 and also on 4; if you prefer
that "inconclusive" does not block merging, set `continue-on-error` on the step or inspect
the `exit-code` output. A build failure exits with 3 and prints the end of the build output.

The SVG is attached as an artifact. A GitHub comment cannot embed an artifact, so the comment
contains the tables; to embed the image, publish `diff.svg` somewhere with a stable URL and
pass `--image-url` to `blamegraph report`.

## Pull requests from forks

Pull requests from forks run with a read-only token and no secrets, so the action does not
comment on them (the gate itself still runs and fails the check). To get the comment anyway, use
two workflows, as in `examples/workflows/perf-fork-safe.yml` and `perf-comment.yml`:

1. The `pull_request` workflow runs the pull request's code with no privileges and uploads the
   report as an artifact (`comment: "false"`).
2. A `workflow_run` workflow, which runs from the default branch with a token that may comment,
   downloads that artifact and posts `report.md`. It never checks out or executes anything from
   the pull request, and it accepts only a numeric pull request number from the artifact.

Do **not** use `pull_request_target` together with a checkout of the pull request: that runs
untrusted code with write access and secrets. Treat the artifact as untrusted data: it is posted
as Markdown, so a fork can control the text of the comment, but not run code in your repository.

## Baseline artifact mode

Store runs of `main` once a night (`mode: record-baseline`, which builds and profiles head only)
and compare pull requests with `baseline: <dir>`, which then builds and runs only the head. See
`examples/workflows/nightly-baseline.yml` and `pull-request-baseline.yml`. This halves the pull-request job time but compares runs
taken at different times, which is noisier; raise `runs` and keep the same runner type.

## Tuning

* More runs make smaller changes detectable; cost grows linearly. Start with 10 to 15.
* Make the profiled command run for at least a few hundred milliseconds so that
  `sample_hz = 999` collects hundreds of samples.
* Check your noise first: run `gate` with the same binary as base and head a few times. You
  should get `PASS`. If you get `INCONCLUSIVE`, the machine is too noisy for the thresholds.
* Raise `min_rel` rather than lowering `fdr` if you want fewer alerts about small changes.
