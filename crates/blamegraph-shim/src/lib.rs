//! `LD_PRELOAD` shim that counts allocations and allocated bytes by call stack.
//!
//! Load it with `LD_PRELOAD=libblamegraph_shim.so BLAMEGRAPH_ALLOC_OUT=report.txt ./app`.
//! At exit it writes one line per distinct stack: `root;...;leaf <count> <bytes>`.
//!
//! Hooked: `malloc`, `calloc`, `realloc` and `reallocarray` (each counted as one allocation of
//! the requested size; `realloc` of the new size), `posix_memalign`, `aligned_alloc`,
//! `memalign`, `valloc`, `pvalloc`, and the prefixed entry points of jemalloc (`je_*`,
//! `_rjem_*`), mimalloc (`mi_*`) and tcmalloc (`tc_*`) in shared libraries. `free` is only
//! counted. The table is lock-free, a thread-local flag keeps the shim from recording its own
//! allocations, a forked child starts from an empty table and every process appends its own
//! report to `BLAMEGRAPH_ALLOC_OUT`.
//!
//! Limits: glibc on Linux, dynamically linked programs. Frames are written as
//! `name` for exported symbols and `module+0xoffset` otherwise; `blamegraph` resolves the
//! latter from the executable's symbol table.

pub mod report;

#[cfg(any(target_os = "linux", blamegraph_check))]
mod hooks;
