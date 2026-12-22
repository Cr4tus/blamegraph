# How it works

## Data flow

```text
run     base, head commands --perf record / perf script--> <out>/{base,head}/run-NNNN/
compare <out>/base, <out>/head --Mann-Whitney, HL shift, BH--> <out>/verdict.json
report  verdict.json + runs --> report.md, report.sarif, diff.svg
gate    run + compare + report, exit code = verdict
```

All steps work on plain files, so a CI job can run `run` on one machine and `compare` on
another, or keep the result directory as an artifact.

## Collecting a run

For each run of each version, in the order base, head, base, head, ...:

* **CPU.** `perf record -F <hz> -e cpu-clock --call-graph <fp|dwarf|lbr>` runs the command.
  `cpu-clock` is a software clock, so it works without a hardware PMU (virtual machines) but
  samples by time, not by cycles. When `perf_event_paranoid` forbids kernel profiling, the run
  is repeated once with `cpu-clock:u` and user call chains only, and the result carries a
  warning. `perf script --no-inline` is parsed into folded stacks (`crates/blamegraph-core/src/perfscript.rs`).
  Symbol offsets and Rust hash suffixes are removed so that the same function in two builds
  has the same name. Wall time is the duration of the whole `perf record` invocation, which
  is the same overhead for both versions.
* **Allocations.** A second execution runs with `LD_PRELOAD=libblamegraph_shim.so`. The shim
  counts `malloc`, `calloc` and `realloc` calls and bytes by call stack and writes the report
  at exit (`BLAMEGRAPH_ALLOC_OUT`). Allocations are attributed to the caller of `malloc`.
* **Lock contention.** A third execution records `syscalls:sys_enter_futex` with call stacks.
  Kernel frames, libc and the standard library's frames are dropped so that events are
  attributed to the application function that took the lock. The count includes futex wake
  calls, so it is a proxy for contention, not a wait time. If the tracepoint is not
  available the metric is skipped with a warning.
* **Latency.** If the program writes latencies to the file named by
  `BLAMEGRAPH_LATENCY_FILE` (one number in milliseconds per line, or a JSON array), they are
  used. Otherwise the whole command is timed `run.latency_iterations` times. Percentiles p50,
  p95, p99 and p99.9 are computed per run with an HdrHistogram (3 significant digits), and
  each percentile is one observation per run.

The `perf` calls are behind the `Collector` trait (`crates/blamegraph/src/collect.rs`), which
is how the pipeline is tested without perf.

## Analysis

See [statistics.md](statistics.md).

## Reports

* `report.md`: the pull-request comment, starting with `<!-- blamegraph -->` so CI can
  update its own comment.
* `report.sarif`: SARIF 2.1.0 results, one per culprit.
* `verdict.json`: everything, including every tested metric and the seed.
* `diff.svg`: a differential flamegraph made with `inferno`. The group profiles are summed and
  normalised to equal totals; red frames have more samples in head, blue fewer.

## Crates

| Crate | Role |
|---|---|
| `blamegraph-core` | Statistics, data model, configuration, perf-script and folded-stack parsing, report rendering. No I/O. |
| `blamegraph` | The command-line tool: running processes, result directories, flamegraph SVG. |
| `blamegraph-shim` | The `LD_PRELOAD` allocation counter. Not published to crates.io. |
| `testbed` | Programs with injected regressions for the integration tests. Not published. |

## Performance of blamegraph itself

Measured with `cargo bench -p blamegraph-core` (criterion, release build, one Apple silicon
laptop; treat the numbers as orders of magnitude):

| Benchmark | Time |
|---|---|
| Parse 50,000 `perf script` samples with three frames each | 19 ms |
| Parse a small folded profile | 66 ns |
| Exact Mann-Whitney test, 20 against 20 runs | 80 microseconds |
| Full analysis, 300 functions, 10 runs per side, no candidates | 1.9 ms |

Collecting runs is dominated by running your program and `perf`, not by blamegraph. The tool
was not profiled with `perf` itself because the development machine was not Linux.
