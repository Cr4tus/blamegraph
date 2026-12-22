//! The interposed allocator entry points.
//!
//! glibc's own functions are reached through its `__libc_*` exports, which avoids `dlsym`
//! (it allocates and would recurse into the hooks). Allocators that live in other shared
//! objects (jemalloc, mimalloc, tcmalloc with prefixed names) are reached with
//! `dlsym(RTLD_NEXT, ...)`, resolved lazily and cached.

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use blamegraph_alloc::table::StackTable;

use crate::report::report_line;

const SLOTS: usize = 1 << 14;
const DEPTH: usize = 48;
const OUT_ENV: &str = "BLAMEGRAPH_ALLOC_OUT";
const ENOMEM: c_int = 12;
const EINVAL: c_int = 22;

unsafe extern "C" {
    fn __libc_malloc(size: usize) -> *mut c_void;
    fn __libc_calloc(n: usize, size: usize) -> *mut c_void;
    fn __libc_realloc(p: *mut c_void, size: usize) -> *mut c_void;
    fn __libc_free(p: *mut c_void);
    fn __libc_memalign(align: usize, size: usize) -> *mut c_void;
    fn __libc_valloc(size: usize) -> *mut c_void;
    fn __libc_pvalloc(size: usize) -> *mut c_void;
    fn __errno_location() -> *mut c_int;
    fn backtrace(buf: *mut *mut c_void, size: c_int) -> c_int;
    fn backtrace_symbols(buf: *const *mut c_void, size: c_int) -> *mut *mut c_char;
    fn atexit(cb: extern "C" fn()) -> c_int;
    fn pthread_atfork(
        prepare: Option<extern "C" fn()>,
        parent: Option<extern "C" fn()>,
        child: Option<extern "C" fn()>,
    ) -> c_int;
    fn getpid() -> c_int;
    #[link_name = "dlsym"]
    fn dlsym_(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

#[link(name = "dl")]
unsafe extern "C" {}

static TABLE: StackTable<SLOTS, DEPTH> = StackTable::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static FREES: AtomicU64 = AtomicU64::new(0);
static OWNER_PID: AtomicU64 = AtomicU64::new(0);

thread_local! {
    // Set while this thread is inside the shim, so allocations made by the shim itself (and
    // by `backtrace` loading libgcc) go straight to the real allocator instead of recursing.
    // `const` initialisation and no destructor mean this never allocates.
    static IN_SHIM: Cell<bool> = const { Cell::new(false) };
}

/// Records one allocation of `bytes` bytes at the current stack.
#[inline(never)]
fn record(bytes: usize) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let reentered = IN_SHIM.try_with(|c| c.replace(true)).unwrap_or(true);
    if reentered {
        return;
    }
    let mut raw: [*mut c_void; DEPTH] = [std::ptr::null_mut(); DEPTH];
    // SAFETY: `raw` has room for DEPTH pointers and DEPTH is passed as the capacity.
    let n = unsafe { backtrace(raw.as_mut_ptr(), DEPTH as c_int) }.max(0) as usize;
    let mut frames = [0usize; DEPTH];
    for (dst, src) in frames.iter_mut().zip(&raw[..n]) {
        *dst = *src as usize;
    }
    TABLE.record(&frames[..n], bytes as u64);
    let _ = IN_SHIM.try_with(|c| c.set(false));
}

#[inline]
fn note(p: *mut c_void, bytes: usize) {
    if !p.is_null() {
        record(bytes);
    }
}

fn set_errno(e: c_int) {
    // SAFETY: `__errno_location` returns the calling thread's valid errno slot.
    unsafe { *__errno_location() = e };
}

/// Interposed `malloc`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    // SAFETY: forwards the caller's request unchanged to glibc's allocator.
    let p = unsafe { __libc_malloc(size) };
    note(p, size);
    p
}

/// Interposed `calloc`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn calloc(n: usize, size: usize) -> *mut c_void {
    // SAFETY: forwards the caller's request unchanged to glibc's allocator.
    let p = unsafe { __libc_calloc(n, size) };
    // On overflow glibc returns null, so `saturating_mul` is only reached for real blocks.
    note(p, n.saturating_mul(size));
    p
}

/// Interposed `realloc`, counted as one allocation of the new size. `realloc(p, 0)` frees in
/// glibc and returns null, which is not counted.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn realloc(old: *mut c_void, size: usize) -> *mut c_void {
    // SAFETY: `old` is forwarded unchanged; the caller guarantees it came from this allocator.
    let p = unsafe { __libc_realloc(old, size) };
    note(p, size);
    p
}

/// Interposed `reallocarray`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reallocarray(old: *mut c_void, n: usize, size: usize) -> *mut c_void {
    let Some(total) = n.checked_mul(size) else {
        set_errno(ENOMEM);
        return std::ptr::null_mut();
    };
    // SAFETY: as for `realloc`; the size was checked for overflow above.
    let p = unsafe { __libc_realloc(old, total) };
    note(p, total);
    p
}

/// Interposed `free`; only counts calls.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(p: *mut c_void) {
    if !p.is_null() && ENABLED.load(Ordering::Relaxed) {
        FREES.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: `p` is forwarded unchanged; the caller guarantees it came from this allocator.
    unsafe { __libc_free(p) }
}

/// Interposed `memalign`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memalign(align: usize, size: usize) -> *mut c_void {
    // SAFETY: forwards the caller's request unchanged; glibc validates the alignment.
    let p = unsafe { __libc_memalign(align, size) };
    note(p, size);
    p
}

/// Interposed `aligned_alloc`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aligned_alloc(align: usize, size: usize) -> *mut c_void {
    // glibc's own `aligned_alloc` does not insist on `size % align == 0` either.
    // SAFETY: forwards the caller's request unchanged; glibc validates the alignment.
    let p = unsafe { __libc_memalign(align, size) };
    note(p, size);
    p
}

fn memalign_checked(out: *mut *mut c_void, align: usize, size: usize) -> c_int {
    if !align.is_power_of_two() || align & (std::mem::size_of::<*mut c_void>() - 1) != 0 {
        return EINVAL;
    }
    // SAFETY: the alignment was validated above.
    let p = unsafe { __libc_memalign(align, size) };
    if p.is_null() {
        return ENOMEM;
    }
    // SAFETY: the caller of `posix_memalign` passes a valid place for the result.
    unsafe { *out = p };
    record(size);
    0
}

/// Interposed `posix_memalign`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn posix_memalign(out: *mut *mut c_void, align: usize, size: usize) -> c_int {
    memalign_checked(out, align, size)
}

/// Interposed `valloc`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn valloc(size: usize) -> *mut c_void {
    // SAFETY: forwards the caller's request unchanged to glibc's allocator.
    let p = unsafe { __libc_valloc(size) };
    note(p, size);
    p
}

/// Interposed `pvalloc`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pvalloc(size: usize) -> *mut c_void {
    // SAFETY: forwards the caller's request unchanged to glibc's allocator.
    let p = unsafe { __libc_pvalloc(size) };
    note(p, size);
    p
}

// ---- allocators in other shared objects, reached through `dlsym(RTLD_NEXT)` ----

const NOT_FOUND: usize = 1;

/// Reinterprets the address `dlsym` returned as a function pointer.
///
/// # Safety
/// `F` must be a function pointer type matching the function at `addr`.
unsafe fn cast<F: Copy>(addr: usize) -> F {
    assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<usize>());
    // SAFETY: sizes match (asserted) and the caller guarantees `F` fits the function.
    unsafe { std::mem::transmute_copy(&addr) }
}

/// Looks up `name` (NUL-terminated) in the objects after this one and caches the answer.
fn next_symbol(slot: &AtomicUsize, name: &'static str) -> Option<usize> {
    debug_assert!(name.ends_with('\0'));
    let mut p = slot.load(Ordering::Relaxed);
    if p == 0 {
        // `dlsym` may allocate; keep that out of the table.
        let prev = IN_SHIM.try_with(|c| c.replace(true)).unwrap_or(true);
        // SAFETY: RTLD_NEXT is the pseudo-handle -1 and `name` is NUL-terminated.
        let sym = unsafe { dlsym_(usize::MAX as *mut c_void, name.as_ptr().cast()) } as usize;
        let _ = IN_SHIM.try_with(|c| c.set(prev));
        p = if sym == 0 { NOT_FOUND } else { sym };
        slot.store(p, Ordering::Relaxed);
    }
    (p != NOT_FOUND).then_some(p)
}

/// `name(size) -> ptr`: counts one allocation of `size`.
macro_rules! forward_size {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(size: usize) -> *mut c_void {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                set_errno(ENOMEM);
                return std::ptr::null_mut();
            };
            type Sig = unsafe extern "C" fn(usize) -> *mut c_void;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's argument is forwarded unchanged.
            let p = unsafe { f(size) };
            note(p, size);
            p
        }
    )+};
}

/// `name(n, size) -> ptr`.
macro_rules! forward_calloc {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(n: usize, size: usize) -> *mut c_void {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                set_errno(ENOMEM);
                return std::ptr::null_mut();
            };
            type Sig = unsafe extern "C" fn(usize, usize) -> *mut c_void;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            let p = unsafe { f(n, size) };
            note(p, n.saturating_mul(size));
            p
        }
    )+};
}

/// `name(ptr, size) -> ptr` (realloc-like).
macro_rules! forward_realloc {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(old: *mut c_void, size: usize) -> *mut c_void {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                set_errno(ENOMEM);
                return std::ptr::null_mut();
            };
            type Sig = unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            let p = unsafe { f(old, size) };
            note(p, size);
            p
        }
    )+};
}

/// `name(ptr)`: counts the call.
macro_rules! forward_free {
    ($($sym:ident),+) => {$(
        /// Interposed deallocation entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(p: *mut c_void) {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                return;
            };
            if !p.is_null() && ENABLED.load(Ordering::Relaxed) {
                FREES.fetch_add(1, Ordering::Relaxed);
            }
            type Sig = unsafe extern "C" fn(*mut c_void);
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's argument is forwarded unchanged.
            unsafe { f(p) }
        }
    )+};
}

/// `name(align, size) -> ptr`.
macro_rules! forward_memalign {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(align: usize, size: usize) -> *mut c_void {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                set_errno(ENOMEM);
                return std::ptr::null_mut();
            };
            type Sig = unsafe extern "C" fn(usize, usize) -> *mut c_void;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            let p = unsafe { f(align, size) };
            note(p, size);
            p
        }
    )+};
}

/// `name(size, align) -> ptr` (mimalloc's argument order).
macro_rules! forward_size_align {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(size: usize, align: usize) -> *mut c_void {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                set_errno(ENOMEM);
                return std::ptr::null_mut();
            };
            type Sig = unsafe extern "C" fn(usize, usize) -> *mut c_void;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            let p = unsafe { f(size, align) };
            note(p, size);
            p
        }
    )+};
}

/// `name(void **out, align, size) -> int`.
macro_rules! forward_posix_memalign {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(out: *mut *mut c_void, align: usize, size: usize) -> c_int {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                return ENOMEM;
            };
            type Sig = unsafe extern "C" fn(*mut *mut c_void, usize, usize) -> c_int;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            let r = unsafe { f(out, align, size) };
            if r == 0 {
                record(size);
            }
            r
        }
    )+};
}

/// jemalloc's extended API `name(size, flags) -> ptr`.
macro_rules! forward_mallocx {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(size: usize, flags: c_int) -> *mut c_void {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                set_errno(ENOMEM);
                return std::ptr::null_mut();
            };
            type Sig = unsafe extern "C" fn(usize, c_int) -> *mut c_void;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            let p = unsafe { f(size, flags) };
            note(p, size);
            p
        }
    )+};
}

/// jemalloc's extended API `name(ptr, size, flags) -> ptr`.
macro_rules! forward_rallocx {
    ($($sym:ident),+) => {$(
        /// Interposed allocator entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(old: *mut c_void, size: usize, flags: c_int) -> *mut c_void {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                set_errno(ENOMEM);
                return std::ptr::null_mut();
            };
            type Sig = unsafe extern "C" fn(*mut c_void, usize, c_int) -> *mut c_void;
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            let p = unsafe { f(old, size, flags) };
            note(p, size);
            p
        }
    )+};
}

/// jemalloc's `name(ptr, size, flags)` and `name(ptr, flags)` deallocators.
macro_rules! forward_sdallocx {
    ($($sym:ident),+) => {$(
        /// Interposed deallocation entry point of another allocator.
        ///
        /// # Safety
        /// Same contract as the function this one forwards to.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sym(p: *mut c_void, size: usize, flags: c_int) {
            static REAL: AtomicUsize = AtomicUsize::new(0);
            let Some(f) = next_symbol(&REAL, concat!(stringify!($sym), "\0")) else {
                return;
            };
            if !p.is_null() && ENABLED.load(Ordering::Relaxed) {
                FREES.fetch_add(1, Ordering::Relaxed);
            }
            type Sig = unsafe extern "C" fn(*mut c_void, usize, c_int);
            // SAFETY: the symbol of this name has this signature in the allocator we forward to.
            let f = unsafe { cast::<Sig>(f) };
            // SAFETY: the caller's arguments are forwarded unchanged.
            unsafe { f(p, size, flags) }
        }
    )+};
}

// jemalloc with a symbol prefix: `je_` (the default for `--with-jemalloc-prefix=je_`) and
// `_rjem_` (what tikv-jemalloc-sys uses on Linux).
forward_size!(je_malloc, _rjem_malloc, je_valloc, _rjem_valloc);
forward_calloc!(je_calloc, _rjem_calloc);
forward_realloc!(je_realloc, _rjem_realloc);
forward_free!(je_free, _rjem_free);
forward_memalign!(
    je_memalign,
    _rjem_memalign,
    je_aligned_alloc,
    _rjem_aligned_alloc
);
forward_posix_memalign!(je_posix_memalign, _rjem_posix_memalign);
forward_mallocx!(je_mallocx, _rjem_mallocx);
forward_rallocx!(je_rallocx, _rjem_rallocx);
forward_sdallocx!(je_sdallocx, _rjem_sdallocx);

// mimalloc.
forward_size!(mi_malloc, mi_zalloc);
forward_calloc!(mi_calloc);
forward_realloc!(mi_realloc);
forward_free!(mi_free);
forward_size_align!(mi_malloc_aligned, mi_zalloc_aligned);
forward_posix_memalign!(mi_posix_memalign);
forward_memalign!(mi_memalign, mi_aligned_alloc);

// tcmalloc (gperftools).
forward_size!(tc_malloc, tc_valloc, tc_pvalloc);
forward_calloc!(tc_calloc);
forward_realloc!(tc_realloc);
forward_free!(tc_free);
forward_memalign!(tc_memalign);
forward_posix_memalign!(tc_posix_memalign);

extern "C" fn dump() {
    // A forked child inherits this handler; only the process that owns the table reports.
    // SAFETY: `getpid` has no preconditions.
    if unsafe { getpid() } as u64 != OWNER_PID.load(Ordering::Relaxed) {
        return;
    }
    ENABLED.store(false, Ordering::SeqCst);
    // Everything below allocates; keep it out of the hooks for good.
    let _ = IN_SHIM.try_with(|c| c.set(true));
    let Some(path) = std::env::var_os(OUT_ENV) else {
        return;
    };
    let mut out = format!(
        "# source blamegraph-shim\n# frees {}\n# dropped {}\n",
        FREES.load(Ordering::Relaxed),
        TABLE.dropped()
    );
    TABLE.for_each(|frames, count, bytes| {
        let ptrs: Vec<*mut c_void> = frames.iter().map(|&a| a as *mut c_void).collect();
        // SAFETY: `ptrs` holds `ptrs.len()` pointers and that count is passed alongside.
        let syms = unsafe { backtrace_symbols(ptrs.as_ptr(), ptrs.len() as c_int) };
        if syms.is_null() {
            return;
        }
        let mut names = Vec::with_capacity(ptrs.len());
        for i in 0..ptrs.len() {
            // SAFETY: `syms` is an array of `ptrs.len()` NUL-terminated strings and `i` is in range.
            let c = unsafe { CStr::from_ptr(*syms.add(i)) };
            names.push(c.to_string_lossy().into_owned());
        }
        // SAFETY: `syms` was returned by `backtrace_symbols` and is freed exactly once.
        unsafe { __libc_free(syms.cast()) };
        if let Some(line) = report_line(&names, count, bytes) {
            out.push_str(&line);
            out.push('\n');
        }
    });
    // Append, in one write: forked or exec'd children report into the same file and blamegraph
    // sums identical stacks.
    let _ = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(out.as_bytes()));
}

/// Runs in a forked child: it inherited the parent's counts, which the parent reports itself.
extern "C" fn after_fork_child() {
    TABLE.clear();
    FREES.store(0, Ordering::Relaxed);
    // SAFETY: `getpid` has no preconditions.
    OWNER_PID.store(unsafe { getpid() } as u64, Ordering::Relaxed);
}

extern "C" fn init() {
    let _ = IN_SHIM.try_with(|c| c.set(true));
    // Load libgcc's unwinder now: its first use allocates.
    let mut warm: [*mut c_void; 4] = [std::ptr::null_mut(); 4];
    // SAFETY: the buffer has room for 4 pointers and 4 is passed as the capacity.
    unsafe { backtrace(warm.as_mut_ptr(), 4) };
    // SAFETY: `getpid` has no preconditions.
    OWNER_PID.store(unsafe { getpid() } as u64, Ordering::Relaxed);
    // SAFETY: `dump` and `after_fork_child` are plain `extern "C"` functions that live for the
    // whole process.
    unsafe {
        atexit(dump);
        pthread_atfork(None, None, Some(after_fork_child));
    }
    let _ = IN_SHIM.try_with(|c| c.set(false));
    ENABLED.store(true, Ordering::SeqCst);
}

#[used]
#[unsafe(link_section = ".init_array")]
static INIT: extern "C" fn() = init;
