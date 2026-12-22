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

Build base and head, then compare:

```yaml
- uses: Cr4tus/blamegraph@v0.1.0
  with:
    base-cmd: /tmp/myapp-base --bench
    head-cmd: /tmp/myapp-head --bench
    runs: "15"
```

The action downloads the release binary and verifies its SHA-256, runs `blamegraph gate`
with the pull request's base and head SHAs (used to map culprits to changed files), uploads
`diff.svg`, `verdict.json`, `report.md` and `report.sarif` as an artifact, and creates or
updates one pull-request comment identified by the `<!-- blamegraph -->` marker. The job
needs `pull-requests: write`. The step fails on exit code 1 and also on 4; if you prefer
that "inconclusive" does not block merging, set `continue-on-error` on the step or inspect
the `exit-code` output.

The SVG is attached as an artifact. A GitHub comment cannot embed an artifact, so the comment
contains the tables; to embed the image, publish `diff.svg` somewhere with a stable URL and
pass `--image-url` to `blamegraph report`.

## Nightly baseline

Store runs of `main` once a night and compare pull requests with `--baseline`. See
`examples/workflows/nightly-baseline.yml`. This halves the pull-request job time but compares runs
taken at different times, which is noisier; raise `runs` and keep the same runner type.

## Tuning

* More runs make smaller changes detectable; cost grows linearly. Start with 10 to 15.
* Make the profiled command run for at least a few hundred milliseconds so that
  `sample_hz = 999` collects hundreds of samples.
* Check your noise first: run `gate` with the same binary as base and head a few times. You
  should get `PASS`. If you get `INCONCLUSIVE`, the machine is too noisy for the thresholds.
* Raise `min_rel` rather than lowering `fdr` if you want fewer alerts about small changes.
