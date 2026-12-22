//! A small program for trying the crate and for blamegraph's tests: `regress base [SPIN]` or
//! `regress head [SPIN]`, where SPIN is the number of busy-loop iterations (default 250 million). `head` allocates three times as much in `build_index`.
//!
//! ```text
//! cargo build --release --example regress --target x86_64-unknown-linux-musl
//! BLAMEGRAPH_ALLOC_OUT=report.txt target/x86_64-unknown-linux-musl/release/examples/regress head
//! ```

use std::alloc::System;
use std::hint::black_box;

use blamegraph_alloc::BlamegraphAlloc;

#[global_allocator]
static ALLOC: BlamegraphAlloc<System> = BlamegraphAlloc::new(System);

#[inline(never)]
fn build_index(n: usize) -> usize {
    let mut blocks: Vec<Box<[u8; 64]>> = Vec::with_capacity(n);
    for _ in 0..n {
        blocks.push(Box::new([0u8; 64]));
    }
    black_box(blocks.len())
}

#[inline(never)]
fn spin(mut x: u64, iters: u64) -> u64 {
    for _ in 0..iters {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        x ^= x >> 29;
    }
    black_box(x)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let head = args.next().as_deref() == Some("head");
    // Enough CPU time by default for a profiler to take samples.
    let iters = args
        .next()
        .and_then(|a| a.parse().ok())
        .unwrap_or(250_000_000);
    spin(1, iters);
    black_box(build_index(black_box(if head { 300_000 } else { 100_000 })));
}
