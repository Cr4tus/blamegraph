//! A `#[global_allocator]` wrapper that records allocation counts, bytes and call stacks for
//! [blamegraph](https://github.com/Cr4tus/blamegraph).
//!
//! Blamegraph measures allocations of dynamically linked glibc programs with an `LD_PRELOAD`
//! shim. That cannot see statically linked or musl programs, or programs with their own
//! allocator. A Rust program can instead wrap its allocator with this crate:
//!
//! ```
//! use blamegraph_alloc::BlamegraphAlloc;
//! use std::alloc::System;
//!
//! #[global_allocator]
//! static ALLOC: BlamegraphAlloc<System> = BlamegraphAlloc::new(System);
//!
//! fn main() {
//!     let v: Vec<u8> = Vec::with_capacity(1024);
//!     drop(v);
//! }
//! ```
//!
//! # Activation
//!
//! Nothing is recorded unless the environment variable `BLAMEGRAPH_ALLOC_OUT` names a file when
//! the first allocation happens. `blamegraph run --metrics alloc` sets it for you. When the
//! variable is absent, the cost per allocation is one relaxed atomic load. When it is set, the
//! report is appended to the file at process exit (through `atexit`, so it is written on
//! `main` returning and on `std::process::exit`, but not on abort or a signal).
//!
//! # Report format
//!
//! The same as the shim writes: one line per distinct stack, `root;...;leaf count bytes`, plus
//! `#` comment lines. Frames are `module+0xoffset`; blamegraph turns them into function names
//! from the program's symbol table, so do not strip the binary (`strip = false`, and
//! `debug = 1` or higher if you want inlined frames to be easier to read).
//!
//! # Accounting
//!
//! Every `alloc` and `alloc_zeroed` counts as one allocation of the requested size. A `realloc`
//! counts as one allocation of the new size (growth patterns are what regress). `dealloc` only
//! increments a free counter, written as a `# frees` comment.
//!
//! # Platform
//!
//! Recording works on Linux (glibc and musl, dynamic and static). On other platforms the
//! wrapper passes every call through and writes no report.
//!
//! # Limits
//!
//! At most 16384 distinct stacks of at most 32 frames each are kept; further new stacks are
//! counted as dropped. Stacks are captured with the unwinder that `std` already links
//! (`_Unwind_Backtrace`), which costs a few microseconds per allocation while recording.

use std::alloc::{GlobalAlloc, Layout};

#[doc(hidden)]
pub mod table;

pub mod report;

#[cfg(target_os = "linux")]
mod recorder;

/// Wraps the allocator `A` and records every allocation when activated.
///
/// See the [crate documentation](crate) for details.
#[derive(Debug, Default, Clone, Copy)]
pub struct BlamegraphAlloc<A> {
    inner: A,
}

impl<A> BlamegraphAlloc<A> {
    /// Wraps `inner`.
    pub const fn new(inner: A) -> Self {
        Self { inner }
    }
}

/// Whether recording is switched on for this process.
///
/// This is only settled after the first allocation; a program using [`BlamegraphAlloc`] always
/// has made one by the time its `main` runs.
pub fn is_recording() -> bool {
    #[cfg(target_os = "linux")]
    {
        recorder::is_on()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Appends the report to the file named by `BLAMEGRAPH_ALLOC_OUT` now, instead of waiting for
/// process exit. Does nothing when recording is off. Safe to call more than once, but every
/// call appends the totals so far.
pub fn write_report() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        recorder::write_report()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
}

// SAFETY: every method forwards to the wrapped allocator with the caller's arguments unchanged
// and returns its result unchanged; the bookkeeping never touches the returned memory.
unsafe impl<A: GlobalAlloc> GlobalAlloc for BlamegraphAlloc<A> {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as ours, forwarded.
        let p = unsafe { self.inner.alloc(layout) };
        #[cfg(target_os = "linux")]
        if !p.is_null() {
            recorder::on_alloc(layout.size());
        }
        p
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as ours, forwarded.
        let p = unsafe { self.inner.alloc_zeroed(layout) };
        #[cfg(target_os = "linux")]
        if !p.is_null() {
            recorder::on_alloc(layout.size());
        }
        p
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        #[cfg(target_os = "linux")]
        recorder::on_free();
        // SAFETY: same contract as ours, forwarded.
        unsafe { self.inner.dealloc(ptr, layout) }
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: same contract as ours, forwarded.
        let p = unsafe { self.inner.realloc(ptr, layout, new_size) };
        #[cfg(target_os = "linux")]
        if !p.is_null() {
            recorder::on_alloc(new_size);
        }
        p
    }
}
