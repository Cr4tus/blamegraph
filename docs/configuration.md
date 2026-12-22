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

[build]                    # used when `gate` or `run` is given refs instead of commands
command = "cargo build --release"   # shell command, run in a checkout of each ref
bin = "target/release/myapp"        # built executable, relative to workdir (or absolute)
args = ["--bench"]                  # arguments of the program
workdir = "."                       # directory inside the repository (relative, no `..`)
timeout_secs = 1800                 # build time limit
cache_dir = ".blamegraph-cache"     # keep built binaries between runs
base_ref = "origin/main"            # revisions to build; head_ref defaults to HEAD
head_ref = "HEAD"
[build.env]                         # for the build and for the program
RUSTFLAGS = "-C force-frame-pointers=yes"
```

The values above are the defaults except for the `exclude` example.

## Baseline mode

The runs of an earlier `blamegraph run` (for example `blamegraph run --head-ref HEAD --build
... --bin ... --out baseline`, or `--base ./app --head ./app`, whose head side is used) stored as
a CI artifact can be used later as the base:
`blamegraph gate --baseline baseline --head ./app`. Only head is executed. Because base and
head then run at different times, expect more noise; use more runs and a dedicated runner.
The baseline directory may be a result directory (its `head` runs are used when it has no
`base` runs) or a directory of `run-NNNN` folders.

## Environment variables

| Variable | Meaning |
|---|---|
| `BLAMEGRAPH_SHIM` | Path to `libblamegraph_shim.so`. Also searched next to the executable. |
| `BLAMEGRAPH_LATENCY_FILE` | Set by blamegraph for the profiled program; write latencies there. |
| `BLAMEGRAPH_ALLOC_OUT` | Set by blamegraph for the shim and for programs using `blamegraph-alloc`; the report is appended to this file. |
| `BLAMEGRAPH_ALLOC_PROFILE` | Set by blamegraph with `--alloc-profile FILE`; the program writes its allocation profile to this path. |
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

## Building git refs

Instead of two ready-made commands, give refs and a build recipe:

```sh
blamegraph gate --base-ref origin/main --head-ref HEAD \
  --build "cargo build --release" --bin target/release/myapp -- --bench
```

Without `--head`, blamegraph:

1. resolves both refs to commits (a shallow clone gets an error that tells you to fetch the
   history: `fetch-depth: 0` in GitHub Actions, or `git fetch --unshallow`);
2. checks each commit out into a temporary `git worktree` under the system temp directory. Your
   working tree and index are never touched, only `.git/worktrees` bookkeeping, which is removed
   again;
3. runs the build command with `sh -c` in `<worktree>/<workdir>` under the time limit. On failure
   the last 60 lines of output are shown and the exit code is 3;
4. copies the executable out, so it does not matter if the next build overwrites it;
5. profiles base and head interleaved, as usual, with `<worktree>/<workdir>` as the working
   directory of the program;
6. removes the worktrees, also when a build fails, the process is interrupted (Ctrl-C or
   SIGTERM, exit code 130) or the statistics are skipped.

Flags (each also exists as a `[build]` key; flags win):

| Flag | Meaning |
|---|---|
| `--base-ref REV` | base revision; omit with `--baseline DIR` |
| `--head-ref REV` | head revision, default `HEAD` |
| `--build CMD` | build recipe |
| `--bin PATH` | built executable, relative to the work directory |
| `-- ARGS...` or `--args STRING` | program arguments |
| `--env KEY=VALUE` | repeatable; build and program |
| `--workdir DIR` | subdirectory to build and run in |
| `--cache-dir DIR` | keep built binaries here |
| `--build-timeout SECS` | default 1800 |

The build recipe sees `BLAMEGRAPH_SIDE` (`base` or `head`), `BLAMEGRAPH_REF_SHA` and, with a
cache directory, `BLAMEGRAPH_CACHE_DIR` (an absolute path; useful as `CARGO_TARGET_DIR`).

**Cache.** With `--cache-dir`, a built executable is stored under the commit, the build command,
`--bin`, the environment, the OS and the CPU architecture, and reused when all of them match.
Only the single executable file is cached: if the program needs files next to it, they come
from the checkout (the working directory), not from the cache. Failed builds are never cached.
In CI, restore the directory with `actions/cache`.

**Limits.** Submodules are not initialised in the worktrees; run `git submodule update --init`
inside your build command if you need them. `--head` or `--base` (commands) cannot be mixed with
the ref flags. `run` with `--head-ref` and no base records head only, which is how a baseline
is stored (`blamegraph run --head-ref HEAD --build ... --bin ... --out baseline`).
