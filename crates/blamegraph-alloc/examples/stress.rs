//! Eight threads allocating at once; used by the tests to check that no allocation is lost.

use std::alloc::System;
use std::hint::black_box;

use blamegraph_alloc::BlamegraphAlloc;

#[global_allocator]
static ALLOC: BlamegraphAlloc<System> = BlamegraphAlloc::new(System);

#[inline(never)]
fn worker_alloc() {
    black_box(Box::new([0u8; 48]));
}

fn main() {
    let threads: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                for _ in 0..20_000 {
                    worker_alloc();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
}
