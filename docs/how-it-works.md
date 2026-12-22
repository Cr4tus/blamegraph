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
* **Allocations.** A second execution measures allocations. First the program's executable
  is inspected (`crates/blamegraph/src/alloc_support.rs`, with a small ELF reader in
  `elf.rs`). Go binaries, statically linked programs, musl programs and programs that embed
  their own allocator are recognised from their sections, interpreter, `DT_NEEDED` entries and
  symbols; the result is a warning of the form `allocation metric unavailable: <reason>. Fix:
  <how>`, which is also stored in the verdict (`notes`) and the Markdown report. The metric is
  then left out instead of recorded as zeros. Otherwise there are three sources, in order:
  1. `--alloc-profile FILE`: the program writes a profile to `FILE` (its path is in
     `BLAMEGRAPH_ALLOC_PROFILE`) and blamegraph reads it. pprof `profile.proto` (gzip or raw;
     Go's `allocs` profile) and the shim's text format are accepted. The protobuf and the
     gzip container are decoded by hand in `pprof.rs`; only raw deflate comes from
     `miniz_oxide`. Sample types `alloc_objects` and `alloc_space` are used; a CPU profile is
     rejected with a message.
  2. A program that contains `blamegraph-alloc` (or the C file) is recognised by a marker
     string and run without the shim. It records itself, activated by
     `BLAMEGRAPH_ALLOC_OUT`.
  3. `LD_PRELOAD=libblamegraph_shim.so`. The shim counts allocations and bytes by call stack
     in a lock-free table (`blamegraph-alloc`'s `StackTable`: open addressing, entries are
     claimed with one compare-and-swap and never removed) and appends the report at exit.
     A thread-local flag stops the shim from recording its own allocations (the unwinder,
     `dlsym`). Hooks: `malloc`, `calloc`, `realloc`, `reallocarray`, `posix_memalign`,
     `aligned_alloc`, `memalign`, `valloc`, `pvalloc`, and, resolved lazily with
     `dlsym(RTLD_NEXT)`, the prefixed entry points of jemalloc (`je_*`, `_rjem_*`, including
     `mallocx`, `rallocx`, `sdallocx`), mimalloc (`mi_*`) and tcmalloc (`tc_*`). Every
     allocation counts once with the requested size; `realloc` counts as one allocation of the
     new size; failed calls and `realloc(p, 0)` are not counted; `free` is only counted, in a
     `# frees` line. `malloc_usable_size` is not hooked because it changes no accounting, and
     `mmap` is not hooked because large `malloc` calls already pass through `malloc` while a
     direct `mmap` is not an allocator call. A forked child clears the table it inherited
     (`pthread_atfork`) so counts are not reported twice; each process appends its own report,
     and identical stacks are summed when blamegraph reads the file.

  Frames the recorders cannot name are written as `module+0xoffset`. blamegraph resolves those
  with the executable's symbol table (`symbolize.rs`), demangles Rust symbols (legacy
  `_ZN...E` without the build-specific hash, and simple v0 paths; v0 paths with generic
  arguments stay mangled) so that function names agree between two builds, and drops the
  allocator glue (`__rust_alloc`, `blamegraph_alloc::...`) from the leaf end of every stack.
  Allocations are attributed to the caller of the allocator.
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
| `blamegraph-alloc` | A `#[global_allocator]` wrapper that records allocations for static and musl Rust programs, plus a C file for static C and C++ programs. |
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
