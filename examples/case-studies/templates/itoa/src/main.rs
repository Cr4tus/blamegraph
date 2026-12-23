// Formats 128-bit integers, most of them above 10^19, which takes itoa's division path.
fn main() {
    let n: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
    let mut buf = itoa::Buffer::new();
    let mut acc = 0usize;
    let mut x: u128 = 0x1234_5678_9abc_def0_1234_5678_9abc_def0;
    for i in 0..n {
        x = x.wrapping_mul(6364136223846793005).wrapping_add((i as u128) | (1u128 << 100));
        acc += buf.format(std::hint::black_box(x)).len();
    }
    println!("{acc}");
}
