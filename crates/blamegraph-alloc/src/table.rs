//! A fixed-size, lock-free table that aggregates allocations by call stack.
//!
//! Not part of the stable API: the `blamegraph-shim` crate reuses it.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Slot key while a thread is still writing the frames of a new entry.
const CLAIMED: u64 = 1;

struct Slot<const DEPTH: usize> {
    /// 0 = empty, 1 = being filled, otherwise the stack hash (always at least 2).
    key: AtomicU64,
    depth: AtomicUsize,
    count: AtomicU64,
    bytes: AtomicU64,
    frames: [AtomicUsize; DEPTH],
}

impl<const DEPTH: usize> Slot<DEPTH> {
    const fn new() -> Self {
        Self {
            key: AtomicU64::new(0),
            depth: AtomicUsize::new(0),
            count: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            frames: [const { AtomicUsize::new(0) }; DEPTH],
        }
    }
}

/// Open-addressing hash table from a stack (leaf first, at most `DEPTH` frames) to counters.
///
/// Entries are never removed, so there is no ABA problem: a slot goes from empty to claimed to
/// published exactly once. When the table is full the sample is counted in `dropped`.
pub struct StackTable<const SLOTS: usize, const DEPTH: usize> {
    slots: [Slot<DEPTH>; SLOTS],
    dropped: AtomicU64,
}

impl<const SLOTS: usize, const DEPTH: usize> Default for StackTable<SLOTS, DEPTH> {
    fn default() -> Self {
        Self::new()
    }
}

fn hash_frames(frames: &[usize]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in frames {
        h ^= *f as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        h ^= h >> 29;
    }
    // 0 and 1 are reserved for "empty" and "claimed".
    h | 2
}

impl<const SLOTS: usize, const DEPTH: usize> StackTable<SLOTS, DEPTH> {
    /// An empty table, usable in a `static`.
    pub const fn new() -> Self {
        Self {
            slots: [const { Slot::<DEPTH>::new() }; SLOTS],
            dropped: AtomicU64::new(0),
        }
    }

    /// Adds one allocation of `bytes` bytes made at `frames` (leaf first; extra frames beyond
    /// `DEPTH` are cut off at the root end).
    pub fn record(&self, frames: &[usize], bytes: u64) {
        let frames = &frames[..frames.len().min(DEPTH)];
        let hash = hash_frames(frames);
        let mut i = (hash as usize) % SLOTS;
        let mut probes = 0;
        while probes < SLOTS {
            let slot = &self.slots[i];
            let key = slot.key.load(Ordering::Acquire);
            if key == 0 {
                if slot
                    .key
                    .compare_exchange(0, CLAIMED, Ordering::Acquire, Ordering::Relaxed)
                    .is_err()
                {
                    continue; // someone else took it; look at the slot again
                }
                for (dst, src) in slot.frames.iter().zip(frames) {
                    dst.store(*src, Ordering::Relaxed);
                }
                slot.depth.store(frames.len(), Ordering::Relaxed);
                slot.key.store(hash, Ordering::Release);
                slot.count.fetch_add(1, Ordering::Relaxed);
                slot.bytes.fetch_add(bytes, Ordering::Relaxed);
                return;
            }
            if key == CLAIMED {
                std::hint::spin_loop();
                continue;
            }
            if key == hash && self.matches(slot, frames) {
                slot.count.fetch_add(1, Ordering::Relaxed);
                slot.bytes.fetch_add(bytes, Ordering::Relaxed);
                return;
            }
            i = (i + 1) % SLOTS;
            probes += 1;
        }
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }

    fn matches(&self, slot: &Slot<DEPTH>, frames: &[usize]) -> bool {
        slot.depth.load(Ordering::Relaxed) == frames.len()
            && frames
                .iter()
                .zip(&slot.frames)
                .all(|(f, s)| s.load(Ordering::Relaxed) == *f)
    }

    /// Calls `f(frames_leaf_first, count, bytes)` for every published entry.
    pub fn for_each(&self, mut f: impl FnMut(&[usize], u64, u64)) {
        let mut buf = [0usize; DEPTH];
        for slot in &self.slots {
            if slot.key.load(Ordering::Acquire) < 2 {
                continue;
            }
            let n = slot.depth.load(Ordering::Relaxed).min(DEPTH);
            for (dst, src) in buf.iter_mut().zip(&slot.frames[..n]) {
                *dst = src.load(Ordering::Relaxed);
            }
            f(
                &buf[..n],
                slot.count.load(Ordering::Relaxed),
                slot.bytes.load(Ordering::Relaxed),
            );
        }
    }

    /// Samples that did not fit because the table was full.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Empties the table. Only call while no other thread records (for example in a forked
    /// child, which has a single thread).
    pub fn clear(&self) {
        for slot in &self.slots {
            slot.key.store(0, Ordering::Relaxed);
            slot.count.store(0, Ordering::Relaxed);
            slot.bytes.store(0, Ordering::Relaxed);
        }
        self.dropped.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn dump<const S: usize, const D: usize>(
        t: &StackTable<S, D>,
    ) -> HashMap<Vec<usize>, (u64, u64)> {
        let mut m = HashMap::new();
        t.for_each(|f, c, b| {
            m.insert(f.to_vec(), (c, b));
        });
        m
    }

    #[test]
    fn aggregates_equal_stacks() {
        let t = StackTable::<64, 8>::new();
        t.record(&[1, 2, 3], 10);
        t.record(&[1, 2, 3], 5);
        t.record(&[1, 2], 7);
        let m = dump(&t);
        assert_eq!(m[&vec![1, 2, 3]], (2, 15));
        assert_eq!(m[&vec![1, 2]], (1, 7));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn long_stacks_are_cut_at_the_root_end() {
        let t = StackTable::<16, 3>::new();
        t.record(&[1, 2, 3, 4, 5], 1);
        assert_eq!(dump(&t)[&vec![1, 2, 3]], (1, 1));
    }

    #[test]
    fn full_table_counts_dropped_samples() {
        let t = StackTable::<4, 2>::new();
        for i in 0..10usize {
            t.record(&[i + 100], 1);
        }
        assert_eq!(dump(&t).len(), 4);
        assert_eq!(t.dropped(), 6);
    }

    #[test]
    fn empty_stack_is_a_valid_key() {
        let t = StackTable::<8, 2>::new();
        t.record(&[], 4);
        t.record(&[], 4);
        assert_eq!(dump(&t)[&vec![]], (2, 8));
    }

    #[test]
    fn clear_empties_the_table() {
        let t = StackTable::<8, 2>::new();
        t.record(&[1], 4);
        t.clear();
        assert!(dump(&t).is_empty());
        t.record(&[1], 2);
        assert_eq!(dump(&t)[&vec![1]], (1, 2));
    }

    #[test]
    fn concurrent_recording_loses_nothing() {
        let t = StackTable::<256, 4>::new();
        std::thread::scope(|s| {
            for th in 0..8usize {
                let t = &t;
                s.spawn(move || {
                    for i in 0..5000usize {
                        // Half the stacks are shared by every thread, half are private.
                        let k = if i % 2 == 0 {
                            i % 16
                        } else {
                            1000 + th * 16 + i % 16
                        };
                        t.record(&[k, 7], 3);
                    }
                });
            }
        });
        let m = dump(&t);
        let (count, bytes) = m.values().fold((0, 0), |a, v| (a.0 + v.0, a.1 + v.1));
        assert_eq!(count, 8 * 5000);
        assert_eq!(bytes, 8 * 5000 * 3);
        assert_eq!(t.dropped(), 0);
    }
}
