//! `LD_PRELOAD` shim that counts allocations and allocated bytes by call stack.
//!
//! Load it with `LD_PRELOAD=libblamegraph_shim.so BLAMEGRAPH_ALLOC_OUT=report.txt ./app`.
//! At exit it writes one line per distinct stack: `root;...;leaf <count> <bytes>`.
//!
//! Limits: glibc on Linux only; hooks `malloc`, `calloc`, `realloc` (counted as an
//! allocation of the new size) and counts `free` calls; `posix_memalign` and friends are not
//! hooked. Frame names come from glibc's `backtrace_symbols`, which only knows exported
//! symbols, so link the program with `-rdynamic` to get names instead of `module+0xoffset`.

pub mod report;

#[cfg(any(target_os = "linux", blamegraph_check))]
mod hooks;
