//! Programs with one deliberately injected regression each.
//!
//! Usage: `testbed <scenario> <base|head>`. Scenarios:
//!
//! * `cpu`: `hot_loop` does 1.6x the work in head.
//! * `alloc`: `build_index` makes 3x as many allocations in head.
//! * `lock`: `contended_update` holds the mutex three times longer in head.
//! * `latency`: 2% of operations are 20x slower in head; the median does not change.
//! * `ir:<percent>`: `hot_loop` does that many percent more work in head. An optional third
//!   argument scales the whole program (default 1, about 6 million loop iterations), so the
//!   same small regression can be measured by callgrind (scale 1) and by sampling (scale 100).
//! * `control`: identical in base and head.
//! * `noisy`: identical in base and head, with run-to-run variation of 50 to 150 percent.
//!
//! Two environment variables tune the `cpu` and `control` scenarios for calibration runs:
//! `TESTBED_SCALE` multiplies the workload (default 1) and `TESTBED_HEAD_FACTOR` replaces the
//! 1.6 slowdown of `hot_loop` in head (for example 1.05 for a 5 percent regression).
//!
//! When `BLAMEGRAPH_LATENCY_FILE` is set the `latency` scenario writes one latency in
//! milliseconds per line to it.

use std::hint::black_box;
use std::sync::Mutex;
use std::time::Instant;

unsafe extern "C" {
    fn malloc(size: usize) -> *mut std::ffi::c_void;
    fn free(p: *mut std::ffi::c_void);
}

/// A positive finite number from the environment, or `default` when unset or invalid.
fn env_factor(name: &str, default: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(default)
}

fn spin(mut x: u64, iters: u64) -> u64 {
    for _ in 0..iters {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        x ^= x >> 29;
    }
    black_box(x)
}

#[inline(never)]
fn parse(iters: u64) -> u64 {
    spin(1, iters)
}

#[inline(never)]
fn hot_loop(iters: u64) -> u64 {
    spin(2, iters)
}

#[inline(never)]
fn io_sim(iters: u64) -> u64 {
    spin(3, iters)
}

fn cpu(head: bool, factor: f64) {
    let scale = env_factor("TESTBED_SCALE", 1.0);
    let slowdown = if head {
        env_factor("TESTBED_HEAD_FACTOR", 1.6)
    } else {
        1.0
    };
    black_box(parse((40_000_000.0 * scale) as u64));
    let iters = (150_000_000.0 * factor * scale * slowdown) as u64;
    black_box(hot_loop(iters));
    black_box(io_sim((20_000_000.0 * scale) as u64));
}

/// Exported so the allocation shim can resolve its name (see build.rs).
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn build_index(n: usize) -> usize {
    let mut blocks = Vec::with_capacity(n);
    for i in 0..n {
        // SAFETY: plain libc allocation of 64 bytes; the pointer is freed below.
        let p = unsafe { malloc(64) };
        blocks.push(black_box(p) as usize + i);
    }
    let total = blocks.len();
    for (i, b) in blocks.into_iter().enumerate() {
        // SAFETY: `b - i` is the pointer returned by `malloc` above, freed exactly once.
        unsafe { free((b - i) as *mut std::ffi::c_void) };
    }
    total
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn render(n: usize) -> usize {
    let mut total = 0;
    for _ in 0..n {
        // SAFETY: plain libc allocation, freed immediately.
        let p = unsafe { malloc(128) };
        total += black_box(p) as usize & 1;
        // SAFETY: `p` came from `malloc` just above.
        unsafe { free(p) };
    }
    total
}

fn alloc(head: bool) {
    black_box(render(160_000));
    black_box(build_index(if head { 2_400_000 } else { 800_000 }));
    black_box(spin(1, 30_000_000));
}

/// A fixed amount of work with one function that does `pct` percent more in head.
fn ir(head: bool, pct: f64, scale: u64) {
    black_box(parse(40_000_000 * scale / 10));
    let hot = 4_000_000.0 * scale as f64 * if head { 1.0 + pct / 100.0 } else { 1.0 };
    black_box(hot_loop(hot as u64));
    black_box(io_sim(20_000_000 * (scale / 2 + 1) / 10));
}

#[inline(never)]
fn contended_update(m: &Mutex<u64>, hold: u64) {
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    *g = spin(*g, hold);
}

fn lock(head: bool) {
    let m = Mutex::new(1);
    let hold = if head { 3_000 } else { 1_000 };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for _ in 0..40_000 {
                    contended_update(&m, hold);
                    black_box(spin(1, 300));
                }
            });
        }
    });
}

fn latency(head: bool) {
    let mut lat = Vec::with_capacity(5_000);
    for i in 0..5_000u64 {
        let t = Instant::now();
        let slow = head && i % 50 == 7;
        black_box(spin(i, if slow { 2_000_000 } else { 100_000 }));
        lat.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    if let Some(path) = std::env::var_os("BLAMEGRAPH_LATENCY_FILE") {
        let text: String = lat.iter().map(|v| format!("{v}\n")).collect();
        if let Err(e) = std::fs::write(&path, text) {
            eprintln!("testbed: cannot write latency file: {e}");
            std::process::exit(1);
        }
    }
}

/// Factor in 0.5..1.5 that differs between runs.
fn jitter() -> f64 {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    0.5 + f64::from(spin(u64::from(n), 8) as u32 % 1000) / 1000.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (scenario, variant) = match (args.get(1), args.get(2)) {
        (Some(s), Some(v)) if v == "base" || v == "head" => (s.as_str(), v.as_str()),
        _ => {
            eprintln!("usage: testbed <cpu|alloc|lock|latency|control|noisy> <base|head>");
            std::process::exit(2);
        }
    };
    let head = variant == "head";
    if let Some(pct) = scenario.strip_prefix("ir:") {
        let pct: f64 = pct.parse().unwrap_or_else(|_| {
            eprintln!("testbed: `{pct}` is not a number");
            std::process::exit(2);
        });
        let scale = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
        ir(head, pct, scale);
        return;
    }
    match scenario {
        "cpu" => cpu(head, 1.0),
        "alloc" => alloc(head),
        "lock" => lock(head),
        "latency" => latency(head),
        "control" => cpu(false, 1.0),
        "noisy" => cpu(false, jitter()),
        other => {
            eprintln!("testbed: unknown scenario `{other}`");
            std::process::exit(2);
        }
    }
}
