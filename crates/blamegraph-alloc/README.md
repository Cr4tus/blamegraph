# blamegraph-alloc

A `#[global_allocator]` wrapper that records allocation counts, bytes and call stacks, for
programs that [blamegraph](https://github.com/Cr4tus/blamegraph)'s `LD_PRELOAD` shim cannot see:
statically linked and musl builds, and programs with their own allocator.

```rust
use blamegraph_alloc::BlamegraphAlloc;
use std::alloc::System;

#[global_allocator]
static ALLOC: BlamegraphAlloc<System> = BlamegraphAlloc::new(System);
```

With `BLAMEGRAPH_ALLOC_OUT` unset, the wrapper costs one atomic load per allocation. With it
set to a file name, the report is appended to that file at exit. `blamegraph run --metrics alloc`
sets the variable and reads the report. Keep the binary unstripped so blamegraph can name the
functions.

Recording works on Linux (glibc and musl, static and dynamic). Elsewhere the wrapper passes
calls through. See the crate documentation for the report format and the accounting rules.

For C and C++ static builds there is `c/blamegraph_alloc.c`; its header comment explains how to
link it.

Licensed under the MIT license.
