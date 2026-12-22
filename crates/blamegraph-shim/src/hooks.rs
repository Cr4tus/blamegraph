//! The interposed allocator entry points and the table of stacks.

use std::cell::{Cell, UnsafeCell};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::report::report_line;

const SLOTS: usize = 1 << 14;
const DEPTH: usize = 24;
const OUT_ENV: &str = "BLAMEGRAPH_ALLOC_OUT";

unsafe extern "C" {
    // glibc exports the real allocator under these names, which lets us avoid `dlsym`
    // (which itself allocates and would recurse into the hooks).
    fn __libc_malloc(size: usize) -> *mut c_void;
    fn __libc_calloc(n: usize, size: usize) -> *mut c_void;
    fn __libc_realloc(p: *mut c_void, size: usize) -> *mut c_void;
    fn __libc_free(p: *mut c_void);
    fn backtrace(buf: *mut *mut c_void, size: c_int) -> c_int;
    fn backtrace_symbols(buf: *const *mut c_void, size: c_int) -> *mut *mut c_char;
    fn atexit(cb: extern "C" fn()) -> c_int;
}

#[derive(Clone, Copy)]
struct Slot {
    hash: u64,
    count: u64,
    bytes: u64,
    depth: usize,
    frames: [usize; DEPTH],
}

const EMPTY: Slot = Slot {
    hash: 0,
    count: 0,
    bytes: 0,
    depth: 0,
    frames: [0; DEPTH],
};

struct Table {
    busy: AtomicBool,
    slots: UnsafeCell<[Slot; SLOTS]>,
}

// SAFETY: every access to `slots` happens while `busy` is held (see `with_table`), so the
// cell is never accessed from two threads at once.
unsafe impl Sync for Table {}

static TABLE: Table = Table {
    busy: AtomicBool::new(false),
    slots: UnsafeCell::new([EMPTY; SLOTS]),
};
static ENABLED: AtomicBool = AtomicBool::new(false);
static FREES: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    // Set while this thread is inside the shim, so allocations made by the shim itself (and
    // by `backtrace` loading libgcc) go straight to glibc instead of recursing. `const`
    // initialisation means this does not allocate.
    static IN_SHIM: Cell<bool> = const { Cell::new(false) };
}

fn with_table<R>(f: impl FnOnce(&mut [Slot; SLOTS]) -> R) -> R {
    while TABLE.busy.swap(true, Ordering::Acquire) {
        std::hint::spin_loop();
    }
    // SAFETY: `busy` is held, giving exclusive access to the slots until it is released below.
    let r = f(unsafe { &mut *TABLE.slots.get() });
    TABLE.busy.store(false, Ordering::Release);
    r
}

fn hash_frames(frames: &[usize]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in frames {
        h ^= *f as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h | 1 // never zero, zero marks an empty slot
}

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
    let hash = hash_frames(&frames[..n]);
    with_table(|slots| {
        let mut i = (hash as usize) % SLOTS;
        for _ in 0..SLOTS {
            let s = &mut slots[i];
            if s.hash == 0 {
                *s = Slot {
                    hash,
                    count: 1,
                    bytes: bytes as u64,
                    depth: n,
                    frames,
                };
                return;
            }
            if s.hash == hash && s.depth == n && s.frames[..n] == frames[..n] {
                s.count += 1;
                s.bytes += bytes as u64;
                return;
            }
            i = (i + 1) % SLOTS;
        }
        DROPPED.fetch_add(1, Ordering::Relaxed);
    });
    let _ = IN_SHIM.try_with(|c| c.set(false));
}

/// Interposed `malloc`.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    // SAFETY: forwards the caller's request unchanged to glibc's allocator.
    let p = unsafe { __libc_malloc(size) };
    if !p.is_null() {
        record(size);
    }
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
    if !p.is_null() {
        record(n.saturating_mul(size));
    }
    p
}

/// Interposed `realloc`, counted as one allocation of the new size.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn realloc(old: *mut c_void, size: usize) -> *mut c_void {
    // SAFETY: `old` is forwarded unchanged; the caller guarantees it came from this allocator.
    let p = unsafe { __libc_realloc(old, size) };
    if !p.is_null() {
        record(size);
    }
    p
}

/// Interposed `free`; only counts calls.
///
/// # Safety
/// Same contract as the libc function of that name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(p: *mut c_void) {
    if !p.is_null() {
        FREES.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: `p` is forwarded unchanged; the caller guarantees it came from this allocator.
    unsafe { __libc_free(p) }
}

extern "C" fn dump() {
    ENABLED.store(false, Ordering::SeqCst);
    // Everything below allocates; keep it out of the hooks for good.
    let _ = IN_SHIM.try_with(|c| c.set(true));
    let Some(path) = std::env::var_os(OUT_ENV) else {
        return;
    };
    let snapshot: Vec<Slot> =
        with_table(|slots| slots.iter().filter(|s| s.hash != 0).copied().collect());
    let mut out = format!(
        "# frees {}\n# dropped {}\n",
        FREES.load(Ordering::Relaxed),
        DROPPED.load(Ordering::Relaxed)
    );
    for s in snapshot {
        let ptrs: Vec<*mut c_void> = s.frames[..s.depth]
            .iter()
            .map(|&a| a as *mut c_void)
            .collect();
        // SAFETY: `ptrs` holds `s.depth` pointers and that count is passed alongside.
        let syms = unsafe { backtrace_symbols(ptrs.as_ptr(), ptrs.len() as c_int) };
        if syms.is_null() {
            continue;
        }
        let mut names = Vec::with_capacity(ptrs.len());
        for i in 0..ptrs.len() {
            // SAFETY: `syms` is an array of `ptrs.len()` NUL-terminated strings and `i` is in range.
            let c = unsafe { CStr::from_ptr(*syms.add(i)) };
            names.push(c.to_string_lossy().into_owned());
        }
        // SAFETY: `syms` was returned by `backtrace_symbols` and is freed exactly once.
        unsafe { __libc_free(syms.cast()) };
        if let Some(line) = report_line(&names, s.count, s.bytes) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    let _ = std::fs::write(path, out);
}

extern "C" fn init() {
    let _ = IN_SHIM.try_with(|c| c.set(true));
    // Load libgcc's unwinder now: its first use allocates.
    let mut warm: [*mut c_void; 4] = [std::ptr::null_mut(); 4];
    // SAFETY: the buffer has room for 4 pointers and 4 is passed as the capacity.
    unsafe { backtrace(warm.as_mut_ptr(), 4) };
    // SAFETY: `dump` is a plain `extern "C"` function that lives for the whole process.
    unsafe { atexit(dump) };
    let _ = IN_SHIM.try_with(|c| c.set(false));
    ENABLED.store(true, Ordering::SeqCst);
}

#[used]
#[unsafe(link_section = ".init_array")]
static INIT: extern "C" fn() = init;
