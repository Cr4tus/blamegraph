# Configuration

`blamegraph.toml` in the working directory (or `--config FILE`). Every key is optional;
unknown keys are errors. Command-line flags override the file.

```toml
[run]
runs = 10                  # runs per version
warmup = 1                 # unrecorded runs per version before measuring
sample_hz = 999            # perf sampling frequency
metrics = ["cpu"]          # any of: cpu, alloc, lock, latency, instructions
demangle = true            # let perf script demangle symbols
call_graph = "fp"          # perf call-graph mode: fp, dwarf, lbr or auto
dwarf_stack_bytes = 8192   # stack copied per sample in dwarf mode (multiple of 8, at most 65528)
instructions_source = "auto"  # auto, perf (hardware counter) or callgrind (valgrind)
latency_iterations = 20    # whole-command timings per run when the program writes no latency file

[stats]
fdr = 0.05                 # Benjamini-Hochberg false discovery rate
confidence = 0.95          # bootstrap interval level
bootstrap = 2000           # resamples
min_runs = 5               # fewer runs per side is inconclusive
max_cv = 0.30              # wall-time coefficient of variation above this is noisy
seed = 1                   # seed for the bootstrap; shown in every report
noise_floor = 0.002        # deterministic metrics: relative changes below this are jitter
min_runs_deterministic = 3 # runs per side needed when only callgrind counts are compared

[quality]
action = "inconclusive"    # inconclusive, warn or off: what to do about unusable call stacks
warn_bad_share = 0.2       # share of unusable samples that triggers a warning
max_bad_share = 0.5        # share above which the stacks count as poor
min_samples = 50           # fewer CPU samples than this are too few to judge

# A change must exceed both values to count. Units: seconds, bytes, allocations,
# futex calls, milliseconds.
[thresholds.wall]
min_rel = 0.05
min_abs = 0.010
[thresholds.cpu]
min_rel = 0.10
min_abs = 0.010
[thresholds.alloc_bytes]
min_rel = 0.10
min_abs = 4096.0
[thresholds.alloc_count]
min_rel = 0.10
min_abs = 100.0
[thresholds.lock]
min_rel = 0.20
min_abs = 50.0
[thresholds.latency]
min_rel = 0.10
min_abs = 0.1
[thresholds.instructions]   # instructions per function
min_rel = 0.01
min_abs = 100000.0

[filter]
include = []               # if not empty, only matching functions are compared
exclude = ["[unknown]", "std::*"]   # `*` matches any text

[baseline]
path = "baseline"          # compare against stored runs instead of running a base command
```

The values above are the defaults except for the `exclude` example.

## Baseline mode

`blamegraph run --head ./app --out baseline` (or the `head` side of any earlier result)
stored as a CI artifact can be used later as the base:
`blamegraph gate --baseline baseline --head ./app`. Only head is executed. Because base and
head then run at different times, expect more noise; use more runs and a dedicated runner.
The baseline directory may be a result directory (its `head` runs are used when it has no
`base` runs) or a directory of `run-NNNN` folders.

## Environment variables

| Variable | Meaning |
|---|---|
| `BLAMEGRAPH_SHIM` | Path to `libblamegraph_shim.so`. Also searched next to the executable. |
| `BLAMEGRAPH_LATENCY_FILE` | Set by blamegraph for the profiled program; write latencies there. |
| `BLAMEGRAPH_ALLOC_OUT` | Set by blamegraph for the shim. |
| `NO_COLOR` | Disables coloured output. |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | No regression |
| 1 | Confirmed regression |
| 2 | Usage or configuration error (bad flag, bad config, command not found, missing input) |
| 3 | Environment error (perf missing, not permitted, no samples, missing shim) |
| 4 | Inconclusive: too few runs or too much noise |

## Commands

```text
blamegraph run     --head CMD (--base CMD | --baseline DIR) [-n N] [--metrics a,b] [-o DIR]
blamegraph compare --base DIR --head DIR [--baseline] [--fdr X] [--seed N] [-o DIR]
                   [--git-base REV --git-head REV]
blamegraph report  [DIR] [--formats md,json,sarif,svg] [--image-url URL]
blamegraph gate    <run options> <compare options>
blamegraph doctor  [--binary PATH]
```

`doctor` checks `perf`, `kernel.perf_event_paranoid`, the `cpu-clock`, `cycles`,
`instructions` and futex events, and valgrind. With `--binary` it also reads the ELF file for
a symbol table, debug info, unwind tables and the share of functions that keep a frame
pointer, and prints the fix for each problem. It exits with 3 when something blocks
profiling.

Add `--json` before the subcommand to print JSON instead of text.
