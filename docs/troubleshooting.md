# Troubleshooting

| Symptom | Cause and fix |
|---|---|
| `perf` was not found (exit 3) | Install perf (`linux-perf`, `linux-tools-generic`) and put it on `PATH`. |
| perf is not allowed to sample (exit 3) | `sudo sysctl kernel.perf_event_paranoid=1`, or `-1` for tracepoints. In containers add `--cap-add=PERFMON` and `--security-opt seccomp=unconfined`, or use `--privileged`. |
| perf recorded no samples (exit 3) | The program ends too quickly. Run longer work, or raise `run.sample_hz`. |
| command not found (exit 2) | The first word of `--base` or `--head` is not on `PATH`. Give a path. Commands are split on spaces; use quotes for arguments with spaces. Shell syntax (pipes, `&&`) is not interpreted: wrap it in `sh -c '...'`. |
| Function names are `[unknown]` or hex | The binary lacks symbols or frame pointers. Build with debug info and frame pointers, or set `call_graph = "dwarf"`. Stripped binaries cannot be profiled. Run `blamegraph doctor --binary PATH`. |
| Everything is attributed to `main`, or the result says the call stacks are unusable | Frame pointers are missing in the profiled code (`fp` mode). Build with `RUSTFLAGS="-C force-frame-pointers=yes"` (Rust) or `-fno-omit-frame-pointer` (C, C++) plus debug info (`debug = 1`, `-g`), or set `call_graph = "dwarf"` (raise `dwarf_stack_bytes` for deep stacks), or `call_graph = "auto"`. A pass with poor stacks is reported as inconclusive; `[quality] action = "warn"` only warns. |
| The `instructions` metric fails or reports no source | There is no hardware counter (virtual machines, most shared runners). Install valgrind and set `instructions_source = "callgrind"`. `blamegraph doctor` shows which events work. |
| Callgrind runs take very long | Callgrind is 20 to 50 times slower than native. Use a short workload (a few hundred million instructions) and 3 runs per side. |
| Result is INCONCLUSIVE (exit 4) | Fewer than `min_runs` runs, or wall-time variation above `max_cv`. Use more runs, a quieter machine, or a longer-running workload. Do not just raise `max_cv` without checking A/A noise. |
| Alloc metric fails: shim | Pass `--shim` or set `BLAMEGRAPH_SHIM` to `libblamegraph_shim.so` from the release archive. The shim needs glibc and a dynamically linked program. |
| `allocation metric unavailable` or `partial` | The message names the reason and the fix. Static, musl and Go programs, and programs with their own allocator, need `blamegraph-alloc`, the C file or `--alloc-profile`; see "Allocation support" in the README. |
| Alloc frames look like `app+0x1a2b` | blamegraph resolves these from the executable's symbol table, so the binary must not be stripped. (Frames inside shared libraries, such as libc, keep the `lib+0xoffset` form.) |
| Lock metric skipped | The `syscalls:sys_enter_futex` tracepoint needs root or `perf_event_paranoid=-1` and a mounted tracefs. Rootless containers and virtual machines often cannot mount tracefs. The run continues without that metric. |
| Mapping to changed files says n/a | Pass `--git-base` and `--git-head`, and run inside the repository. The match is by function name in the diff and file name; renamed or generated code may not match. |
| Different results on every run of `compare` | They should be identical. The bootstrap is seeded (`--seed`, default 1). If results differ, the inputs differ. |
| Flamegraph is empty or missing | `diff.svg` needs CPU data in both groups. It is skipped when the `cpu` metric was not collected. |
