//! Linux recorder: activation, stack capture and report writing.

use std::cell::Cell;
use std::ffi::{c_int, c_void};
use std::io::Write as _;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use crate::report::{Resolver, format_line, parse_maps};
use crate::table::StackTable;

const OUT_ENV: &str = "BLAMEGRAPH_ALLOC_OUT";
const SLOTS: usize = 1 << 14;
const DEPTH: usize = 32;
/// The two frames of the recorder itself (`capture` and `record`, both `inline(never)`).
/// The allocator glue above them is removed by blamegraph when it reads the report.
const SKIP: usize = 2;

/// Lets blamegraph see, from the executable alone, that the program records its own
/// allocations. `init` reads it so the linker keeps it.
static MARKER: [u8; 28] = *b"BLAMEGRAPH_ALLOC_MARKER_V1\0\0";

const UNINIT: u8 = 0;
const INITIALIZING: u8 = 1;
const OFF: u8 = 2;
const ON: u8 = 3;

static STATE: AtomicU8 = AtomicU8::new(UNINIT);
static TABLE: StackTable<SLOTS, DEPTH> = StackTable::new();
static FREES: AtomicU64 = AtomicU64::new(0);
static OUT: OnceLock<std::path::PathBuf> = OnceLock::new();
static PID: AtomicU64 = AtomicU64::new(0);

thread_local! {
    // True while this thread is inside the recorder. Allocations made by the recorder itself
    // (unwinder start-up, string formatting) must not be recorded again. `const` initialisation
    // and no destructor mean accessing it never allocates.
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "C" {
    fn atexit(cb: extern "C" fn()) -> c_int;
    fn getpid() -> c_int;
    fn _Unwind_Backtrace(
        trace: extern "C" fn(*mut c_void, *mut c_void) -> c_int,
        arg: *mut c_void,
    ) -> c_int;
    fn _Unwind_GetIP(ctx: *mut c_void) -> usize;
}

pub(crate) fn is_on() -> bool {
    match STATE.load(Ordering::Relaxed) {
        ON => true,
        UNINIT => init(),
        _ => false,
    }
}

#[cold]
#[inline(never)]
fn init() -> bool {
    if STATE
        .compare_exchange(UNINIT, INITIALIZING, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    // SAFETY: `MARKER` is a valid, initialised static.
    let _ = unsafe { std::ptr::read_volatile(MARKER.as_ptr()) };
    // Reading the environment allocates; those calls see INITIALIZING and are not recorded.
    let on = match std::env::var_os(OUT_ENV) {
        Some(p) if !p.is_empty() => {
            let _ = OUT.set(p.into());
            // SAFETY: `getpid` has no preconditions.
            PID.store(unsafe { getpid() } as u64, Ordering::Relaxed);
            // SAFETY: `at_exit` is a plain `extern "C"` function that lives for the whole process.
            let registered = unsafe { atexit(at_exit) };
            registered == 0
        }
        _ => false,
    };
    STATE.store(if on { ON } else { OFF }, Ordering::Release);
    on
}

#[inline(always)]
pub(crate) fn on_alloc(size: usize) {
    if STATE.load(Ordering::Relaxed) == ON || (STATE.load(Ordering::Relaxed) == UNINIT && init()) {
        record(size);
    }
}

#[inline]
pub(crate) fn on_free() {
    if STATE.load(Ordering::Relaxed) == ON {
        FREES.fetch_add(1, Ordering::Relaxed);
    }
}

struct Capture {
    frames: [usize; DEPTH + SKIP],
    n: usize,
}

extern "C" fn trace(ctx: *mut c_void, arg: *mut c_void) -> c_int {
    // SAFETY: `arg` is the `&mut Capture` passed by `capture`, valid for the whole walk.
    let cap = unsafe { &mut *arg.cast::<Capture>() };
    if cap.n == cap.frames.len() {
        return 5; // _URC_END_OF_STACK: stop walking
    }
    // SAFETY: `ctx` is the context the unwinder passes to its callback.
    let ip = unsafe { _Unwind_GetIP(ctx) };
    if ip == 0 {
        return 5;
    }
    cap.frames[cap.n] = ip;
    cap.n += 1;
    0 // _URC_NO_REASON: continue
}

#[inline(never)]
fn capture(cap: &mut Capture) {
    // SAFETY: `trace` matches the callback type and `cap` outlives the call.
    unsafe { _Unwind_Backtrace(trace, (cap as *mut Capture).cast()) };
    // Keeps the call above from becoming a tail call, which would remove this frame and make
    // the number of frames to skip depend on the optimiser.
    std::hint::black_box(&cap.n);
}

#[inline(never)]
fn record(size: usize) {
    // `replace` returns the old value: true means we are already inside the recorder.
    match BUSY.try_with(|b| b.replace(true)) {
        Ok(false) => {}
        _ => return,
    }
    let mut cap = Capture {
        frames: [0; DEPTH + SKIP],
        n: 0,
    };
    capture(&mut cap);
    let skip = SKIP.min(cap.n);
    // These are return addresses. Symbol lookup (done by blamegraph) steps back one byte.
    let mut frames = [0usize; DEPTH];
    let n = cap.n - skip;
    for (dst, src) in frames.iter_mut().zip(&cap.frames[skip..cap.n]) {
        *dst = *src;
    }
    TABLE.record(&frames[..n], size as u64);
    let _ = BUSY.try_with(|b| b.set(false));
}

fn is_fixed_executable(path: &str) -> bool {
    use std::io::Read as _;
    let mut head = [0u8; 18];
    let ok = std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok();
    // ELF: e_type is a little-endian u16 at offset 16; 2 is ET_EXEC. Other byte orders are
    // not supported by this crate's targets.
    ok && &head[..4] == b"\x7fELF" && head[16] == 2
}

fn render() -> String {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let resolver = Resolver::new(parse_maps(&maps), is_fixed_executable);
    let mut out = format!(
        "# source blamegraph-alloc\n# frees {}\n# dropped {}\n",
        FREES.load(Ordering::Relaxed),
        TABLE.dropped()
    );
    TABLE.for_each(|frames, count, bytes| {
        out.push_str(&format_line(frames, &resolver, count, bytes));
        out.push('\n');
    });
    out
}

pub(crate) fn write_report() -> std::io::Result<()> {
    if STATE.load(Ordering::Acquire) != ON {
        return Ok(());
    }
    let Some(path) = OUT.get() else {
        return Ok(());
    };
    // Everything below allocates; keep it out of the table.
    let prev = BUSY.try_with(|b| b.replace(true)).unwrap_or(true);
    let text = render();
    // One `write` on an append-mode file, so reports of several processes do not interleave.
    let r = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()));
    let _ = BUSY.try_with(|b| b.set(prev));
    r
}

extern "C" fn at_exit() {
    // A forked child inherits the exit handler; only the process that activated recording
    // reports, otherwise its totals would be written twice.
    // SAFETY: `getpid` has no preconditions.
    if unsafe { getpid() } as u64 == PID.load(Ordering::Relaxed) {
        let _ = write_report();
    }
}
