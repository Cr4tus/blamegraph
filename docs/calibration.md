# Calibration on GitHub-hosted runners

The simulations in [statistics.md](statistics.md) use synthetic noise. This page reports what
`blamegraph gate` did on real GitHub-hosted runners, measured on 2026-12-22 (a Tuesday, between
17:20 and 18:40 UTC).

## Method

The workflow [`calibration.yml`](../.github/workflows/calibration.yml) (manual or monthly,
never on pull requests) runs the tool in [`tools/calibrate`](../tools/calibrate) on three runner
labels, two separate VMs each. On every VM it installs `perf`, sets
`kernel.perf_event_paranoid=-1`, builds the release binaries with frame pointers, records what
the machine offers, and then loops over comparison cells in round-robin order until a time
budget is used (15 minutes of A/A, then 10 minutes of power sweep):

* **A/A trials.** `testbed <scenario> base` on both sides, so the same binary and the same code
  path. Production defaults: 10 runs per side, 1 warm-up run, interleaved, FDR 0.05, default
  thresholds, `call_graph = "fp"`. Scenarios: `cpu` at workload scales 0.25, 1 and 4 (about 0.1,
  0.4 and 1.4 s per run), `alloc` (through the `LD_PRELOAD` shim) and `latency`. A false
  positive is any trial whose status is `regression`.
* **Sensitive A/A.** The `cpu` scenario again with `min_rel = 0.02` and `min_abs = 0.002` for
  wall and CPU, to find out whether the CPU thresholds could be lowered.
* **Power sweep.** `testbed cpu` with `hot_loop` made 2, 5, 10 and 20 percent slower in head
  (`TESTBED_HEAD_FACTOR`), at the default and at the sensitive thresholds. A detection is a
  `regression` verdict whose culprit list names `hot_loop`. `hot_loop` is about 60 percent of
  the program's CPU time, so a 2 percent slowdown of `hot_loop` is about 1.2 percent of the
  program.
* **Statistics.** Rates carry exact 95 percent Clopper-Pearson intervals. The aggregation is
  unit-tested on synthetic data (`cargo test -p calibrate`).

Three workflow runs were pooled: 51121893329 (one VM per runner label), 51126623683 and
51132895853 (two VMs per label; the last one added the sensitive A/A trials). Raw per-trial
records are the `trials.jsonl` artifacts of those runs; the aggregated report is in
[`calibration-data/`](calibration-data/report.md).

Runner images seen: `ubuntu-latest` was `ubuntu26` image 20261214.36.1, kernel 7.0.0-1024-azure;
`ubuntu-22.04` was image 20261213.390.1, kernel 6.8.0-1077-azure; `ubuntu-24.04-arm` was image
`ubuntu24-arm64` 20261213.212.1, kernel 7.0.0-1020-azure. All have 4 vCPUs. The x86_64 labels
landed on AMD EPYC 9V45, 9V74, 7763 and an Intel Xeon 6973P in different jobs, so one label does
not mean one CPU.

## What the runners support

| | ubuntu-latest | ubuntu-22.04 | ubuntu-24.04-arm |
|---|---|---|---|
| `perf` with `cpu-clock` / `task-clock` | works | works | works |
| `cycles`, `instructions` (hardware counters) | not supported | not supported | work |
| `syscalls:sys_enter_futex` tracepoint | not available | not available | not available |
| `perf` installed from | `linux-tools-$(uname -r)` | same | same |

The x86_64 runners are virtual machines without a PMU, so only software events work. The arm64
runners expose hardware counters, which blamegraph does not use yet. The futex tracepoint was
not available on any runner even with `perf_event_paranoid=-1`, so the **lock metric cannot run
on hosted runners**.

## Results

Pooled over all runner labels, A/A at the default thresholds: **0 false positives in 310
trials (95 percent interval 0 to 1.2 percent)**, and 0 inconclusive results (0 to 1.2 percent).
Per label: ubuntu-latest 0/101 (0 to 3.6), ubuntu-22.04 0/98 (0 to 3.7), ubuntu-24.04-arm 0/111
(0 to 3.3). By metric family: wall 0/310 (0 to 1.2), CPU 0/249 (0 to 1.5), allocated bytes and
allocation count 0/57 each (0 to 6.3), latency 0/52 (0 to 6.8). By workload scale the CPU
scenario had 0/65, 0/64 and 0/63 (each up to about 5.6 percent).

Wall-time coefficient of variation of a group of 10 runs: median 0.2 percent. The 90th
percentile was 7 percent for the shortest workload (scale 0.25, about 0.1 s) and 0.3 to 0.7
percent for the others; the worst single group was 23 percent (arm64, scale 0.25), still below
`max_cv = 0.30`. Between the 15 VMs, the per-VM median CV ranged from 0.1 to 0.5 percent.

Detection power for a slowdown of `hot_loop` (pooled, three label types):

| Slowdown of `hot_loop` | Default thresholds | Sensitive thresholds (2 percent) |
|---:|---|---|
| 2% | 0/43 (0 to 8.2%) | 25/36 = 69% (52 to 84%) |
| 5% | 0/42 (0 to 8.4%) | 33/33 (89 to 100%) |
| 10% | 22/42 = 52% (36 to 68%) | 32/32 (89 to 100%) |
| 20% | 39/39 (91 to 100%) | 32/32 (89 to 100%) |

At the default thresholds the 10 percent row sits exactly on the CPU threshold (`min_rel = 0.10`
of `hot_loop`'s own time), so about half is the expected result, not noise. Per runner type the
10 percent detection rate was 43 percent (ubuntu-latest), 43 percent (ubuntu-22.04) and 71
percent (ubuntu-24.04-arm); the intervals overlap widely. With the sensitive thresholds, A/A
gave 0 false positives in 58 CPU trials (0 to 6.2 percent).

## Conclusions

* **The defaults are justified for CPU-bound, deterministic programs on hosted runners.** No
  false alarm and no inconclusive result in 310 comparisons on three runner types. The upper
  bounds (about 1 to 4 percent per runner label) are what the data supports; they do not prove
  the rate is zero.
* **Run count.** 10 runs were enough here. The noise was low (CV 0.2 percent), so this does not
  say how many runs a noisier program needs.
* **No default changed.** Lowering `thresholds.cpu` to 2 percent would find 5 percent slowdowns
  reliably and 2 percent ones about 70 percent of the time, and A/A stayed quiet in 58 trials.
  But 58 trials cannot exclude a false-positive rate above the 5 percent FDR target (upper
  bound 6.2 percent), so the default stays at 10 percent. Users with a quiet, CPU-bound
  benchmark can set `min_rel = 0.05` and check their own A/A first; this data supports that for
  the testbed only.
* **Small regressions are invisible by design.** A 2 or 5 percent slowdown of a function is
  never reported at the defaults (0 of 85 trials), as documented.

## Where the tool is not reliable, or was not measured

* **The workload is easy.** The testbed is a deterministic integer loop, an allocation loop and a
  timing loop. Real programs with I/O, caches, threads or garbage collection are noisier. These
  results bound the tool's own statistics and the runner noise for CPU-bound work; they do not
  predict the false-positive rate of your program. Run `gate` with the same command on both
  sides on your runner before trusting it.
* **Time of day.** All 667 trials ran within a window of about 80 minutes on one Tuesday (UTC hours 17 and
  18). No claim about daily or weekly noisy-neighbour patterns can be made. The monthly schedule
  will add data points; rerun the workflow at other hours to measure that.
* **Lock metric.** Not measurable on hosted runners (no futex tracepoint). The 9 lock A/A trials
  of the first run passed without any lock data and mean nothing; later runs skipped the lock
  scenario. blamegraph exiting 0 for `metrics = ["lock"]` on a machine without the tracepoint
  was not investigated here and should be checked.
* **Heterogeneous hardware.** The same label ran on four CPU models. Compare base and head on the
  same VM, which the gate does; do not compare against a baseline stored from another VM
  (baseline mode) without measuring that case, which was not measured.
* **Short workloads are noisier.** At about 0.1 s per run the 90th percentile CV was 7 percent
  with one 23 percent group. Make the profiled command run for at least a few hundred
  milliseconds.
* **Sampling frequency and hardware events** were not varied. Only `cpu-clock` sampling at
  999 Hz was used, with frame-pointer unwinding.
* If a metric is too noisy for your program, raise the thresholds, use more runs, or use a
  dedicated runner with a fixed CPU frequency (see [ci-setup.md](ci-setup.md)).

## Reproduce

```sh
gh workflow run calibration.yml -f aa_minutes=15 -f power_minutes=10   # from the default branch
gh run download <run-id> -D calibration-in
cargo run --release -p calibrate -- report --input calibration-in --json report.json --md report.md
```
