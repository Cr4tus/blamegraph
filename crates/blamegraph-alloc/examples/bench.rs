//! Times 300 thousand allocate/free pairs and prints nanoseconds per pair; used to measure the
//! recorder's overhead (`BLAMEGRAPH_ALLOC_OUT` set or not).

use std::alloc::System;
use std::hint::black_box;
use std::time::Instant;

use blamegraph_alloc::BlamegraphAlloc;

#[global_allocator]
static ALLOC: BlamegraphAlloc<System> = BlamegraphAlloc::new(System);

#[inline(never)]
fn level(d: u32) {
    if d > 0 {
        level(d - 1);
        black_box(());
        return;
    }
    black_box(Box::new([0u8; 64]));
}

fn main() {
    const N: u32 = 300_000;
    let t = Instant::now();
    for _ in 0..N {
        level(8);
    }
    println!("{:.1}", t.elapsed().as_nanos() as f64 / f64::from(N));
}
