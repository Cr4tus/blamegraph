use std::hint::black_box;

#[inline(never)]
fn checksum(data: &[u8]) -> u64 {
    data.iter().fold(0u64, |acc, &b| acc.wrapping_mul(31).wrapping_add(u64::from(b)))
}

#[inline(never)]
fn process(data: &[u8], round: u64) -> u64 {
    let sum = checksum(data);
    sum ^ round
}

fn main() {
    let data: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
    let mut total = 0u64;
    for round in 0..150 {
        total = total.wrapping_add(process(black_box(&data), round));
    }
    println!("{total}");
}
