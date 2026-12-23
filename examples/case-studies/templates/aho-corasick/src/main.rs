// Builds a DFA from many patterns, then searches a short text with it.
use aho_corasick::{AhoCorasick, AhoCorasickKind, MatchKind};
fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(3000);
    let mut s: u64 = 88172645463325252;
    let mut patterns = Vec::new();
    for _ in 0..n {
        let mut w: Vec<u8> = Vec::new();
        for _ in 0..(6 + (s % 9)) {
            s ^= s << 13; s ^= s >> 7; s ^= s << 17;
            w.push((s % 256) as u8);
        }
        patterns.push(w);
    }
    let ac = AhoCorasick::builder().kind(Some(AhoCorasickKind::DFA)).match_kind(MatchKind::LeftmostFirst).byte_classes(false).build(&patterns).unwrap();
    let hay: Vec<u8> = patterns.iter().flatten().copied().collect();
    println!("{}", ac.find_iter(&hay[..]).count());
}
