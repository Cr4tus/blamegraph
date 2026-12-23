//! Blame for library time: names the caller in your code, not the library function.
//!
//! A slowdown in your code often shows up as extra time in the standard library or libc: a
//! helper that scans a string twice makes `memchr` and `str::split` slower, and those are the
//! functions with the largest self-time shift. They are not what a developer can change. This
//! module moves such a culprit to the nearest caller that is not library code and lists the
//! library functions it came through.
//!
//! Nothing is tested again here. The shift of a library function was already confirmed by the
//! statistics; this only decides whose code it belongs to, using the stacks of the same runs.

use std::collections::{BTreeMap, BTreeSet};

use crate::analyze::{Culprit, Verdict};
use crate::folded::Folded;
use crate::model::{MetricKind, RunData};
use crate::stats::median;

/// Name prefixes of library and runtime frames (Rust standard library, C++ standard library,
/// glibc internals, the dynamic loader, unresolved symbols).
const LIBRARY_PREFIXES: &[&str] = &[
    "core::",
    "std::",
    "alloc::",
    "<core::",
    "<std::",
    "<alloc::",
    "<&core::",
    "<&std::",
    "<&alloc::",
    "<*const core::",
    "hashbrown::",
    "compiler_builtins::",
    "__rust_",
    "_ZN4core",
    "_ZN3std",
    "_ZN5alloc",
    "_ZNSt",
    "_ZNKSt",
    "_ZSt",
    "_Znwm",
    "_Znam",
    "_ZdlPv",
    "_ZdaPv",
    "__gnu_cxx::",
    "__cxxabiv1::",
    "operator new",
    "operator delete",
    "__libc_",
    "__GI_",
    "__GI___",
    "__mem",
    "__str",
    "__wmem",
    "__wcs",
    "__pthread_",
    "__lll_",
    "_dl_",
    "_int_",
    "_IO_",
    "pthread_",
    "[unknown]",
    "[kernel",
];

/// Names of libc functions that are called by their plain name.
const LIBRARY_NAMES: &[&str] = &[
    "memcpy",
    "memmove",
    "memset",
    "memcmp",
    "memchr",
    "memrchr",
    "bcmp",
    "strlen",
    "strnlen",
    "strcmp",
    "strncmp",
    "strchr",
    "strrchr",
    "strcpy",
    "strncpy",
    "strcat",
    "strstr",
    "strdup",
    "malloc",
    "calloc",
    "realloc",
    "free",
    "cfree",
    "posix_memalign",
    "aligned_alloc",
    "malloc_consolidate",
    "mmap",
    "munmap",
    "brk",
    "madvise",
    "syscall",
    "read",
    "write",
    "futex_wait",
    "sched_yield",
    "_start",
    "clone",
    "clone3",
    "start_thread",
];

/// Whether a frame is library or runtime code rather than the program's own.
///
/// This is a name heuristic. Code of third-party crates is treated as the program's own, so a
/// regression inside a dependency is blamed on the dependency's function.
pub fn is_library_frame(name: &str) -> bool {
    let base = name.split('@').next().unwrap_or(name);
    LIBRARY_NAMES.contains(&base) || LIBRARY_PREFIXES.iter().any(|p| base.starts_with(p))
}

/// A caller must account for at least this share of a library function's growth to be blamed.
const MIN_CALLER_SHARE: f64 = 0.05;

/// The metric kinds that name a culprit through call stacks.
const STACK_KINDS: [MetricKind; 4] = [
    MetricKind::CpuSelf,
    MetricKind::AllocBytes,
    MetricKind::AllocCount,
    MetricKind::Lock,
];

fn profile(run: &RunData, kind: MetricKind) -> Option<(&Folded, f64)> {
    match kind {
        MetricKind::CpuSelf => {
            let per_sample = if run.sample_hz > 0.0 {
                1.0 / run.sample_hz
            } else {
                0.0
            };
            run.cpu.as_ref().map(|f| (f, per_sample))
        }
        MetricKind::AllocBytes => run.alloc_bytes.as_ref().map(|f| (f, 1.0)),
        MetricKind::AllocCount => run.alloc_count.as_ref().map(|f| (f, 1.0)),
        MetricKind::Lock => run.lock.as_ref().map(|f| (f, 1.0)),
        _ => None,
    }
}

/// The nearest frame, searching outwards from the leaf, that is not library code. Falls back
/// to the leaf when the whole stack is library code.
fn owner(frames: &[&str]) -> usize {
    frames
        .iter()
        .rposition(|f| !is_library_frame(f))
        .unwrap_or(frames.len().saturating_sub(1))
}

/// What one run contributes: the cost of every owner (the function itself plus the library
/// time below it), and the cost that library leaves in `libs` pass to each owner.
struct RunCosts {
    own: BTreeMap<String, f64>,
    through: BTreeMap<(String, String), f64>,
}

fn run_costs(folded: &Folded, scale: f64, libs: &BTreeSet<&str>) -> RunCosts {
    let mut out = RunCosts {
        own: BTreeMap::new(),
        through: BTreeMap::new(),
    };
    for (stack, w) in folded.iter() {
        let frames: Vec<&str> = stack.split(';').collect();
        let Some(leaf) = frames.last() else { continue };
        let o = frames[owner(&frames)];
        let cost = w as f64 * scale;
        *out.own.entry(o.to_owned()).or_insert(0.0) += cost;
        if libs.contains(leaf) && o != *leaf {
            *out.through
                .entry(((*leaf).to_owned(), o.to_owned()))
                .or_insert(0.0) += cost;
        }
    }
    out
}

fn med<K: Ord + Clone>(runs: &[BTreeMap<K, f64>], key: &K) -> f64 {
    let v: Vec<f64> = runs
        .iter()
        .map(|m| m.get(key).copied().unwrap_or(0.0))
        .collect();
    median(&v)
}

#[derive(Default)]
struct Routed {
    shift: f64,
    share: f64,
    via: BTreeSet<String>,
}

/// Moves culprits that are library functions to the callers in the program's own code.
///
/// For each library culprit, the stacks that end in it are grouped by their nearest non-library
/// caller. The culprit's shift and share are split among the callers in proportion to how much
/// each caller's cost through that library function grew. A caller that is already a culprit
/// keeps one row, with the library functions listed in `via`. Its base and head values then
/// count the library time below it. A library culprit with no caller in the program's own code
/// stays as it is.
pub fn attribute_culprits(verdict: &mut Verdict, base: &[RunData], head: &[RunData]) {
    for kind in STACK_KINDS {
        let libs: BTreeSet<&str> = verdict
            .culprits
            .iter()
            .filter(|c| c.kind == kind && is_library_frame(&c.name))
            .map(|c| c.name.as_str())
            .collect();
        if libs.is_empty() {
            continue;
        }
        let side = |runs: &[RunData]| -> Vec<RunCosts> {
            runs.iter()
                .filter_map(|r| profile(r, kind).map(|(f, s)| run_costs(f, s, &libs)))
                .collect()
        };
        let (b, h) = (side(base), side(head));
        if b.is_empty() || h.is_empty() {
            continue;
        }
        let through = |rc: &[RunCosts]| rc.iter().map(|r| r.through.clone()).collect::<Vec<_>>();
        let own = |rc: &[RunCosts]| rc.iter().map(|r| r.own.clone()).collect::<Vec<_>>();
        let (b_through, h_through) = (through(&b), through(&h));
        let (b_own, h_own) = (own(&b), own(&h));

        let mut routed: BTreeMap<String, Routed> = BTreeMap::new();
        let mut moved: BTreeSet<String> = BTreeSet::new();
        for c in verdict
            .culprits
            .iter()
            .filter(|c| c.kind == kind && libs.contains(c.name.as_str()))
        {
            let keys: BTreeSet<&(String, String)> = b_through
                .iter()
                .chain(&h_through)
                .flat_map(|m| m.keys())
                .filter(|(l, _)| *l == c.name)
                .collect();
            let deltas: Vec<(&str, f64)> = keys
                .iter()
                .map(|k| (k.1.as_str(), med(&h_through, k) - med(&b_through, k)))
                .filter(|(_, d)| *d > 0.0)
                .collect();
            // Callers that only picked up a sliver of the growth are noise, not culprits.
            let all: f64 = deltas.iter().map(|(_, d)| d).sum();
            let deltas: Vec<(&str, f64)> = deltas
                .into_iter()
                .filter(|(_, d)| *d >= MIN_CALLER_SHARE * all)
                .collect();
            let total: f64 = deltas.iter().map(|(_, d)| d).sum();
            if total <= 0.0 {
                continue;
            }
            moved.insert(c.name.clone());
            for (o, d) in deltas {
                let r = routed.entry(o.to_owned()).or_default();
                r.shift += c.shift * d / total;
                r.share += c.share * d / total;
                r.via.insert(c.name.clone());
            }
        }
        if moved.is_empty() {
            continue;
        }

        let mut culprits: Vec<Culprit> = Vec::new();
        for c in std::mem::take(&mut verdict.culprits) {
            if c.kind == kind && moved.contains(&c.name) {
                continue;
            }
            culprits.push(c);
        }
        for (name, r) in routed {
            let own_values = |c: &mut Culprit| {
                c.base_median = med(&b_own, &name);
                c.head_median = med(&h_own, &name);
            };
            if let Some(c) = culprits
                .iter_mut()
                .find(|c| c.kind == kind && c.name == name)
            {
                c.shift += r.shift;
                c.share += r.share;
                c.via.extend(r.via);
                own_values(c);
            } else {
                let mut c = Culprit {
                    name: name.clone(),
                    kind,
                    shift: r.shift,
                    share: r.share,
                    base_median: 0.0,
                    head_median: 0.0,
                    files: Vec::new(),
                    via: r.via.into_iter().collect(),
                };
                own_values(&mut c);
                culprits.push(c);
            }
        }
        for c in &mut culprits {
            c.via.sort();
            c.via.dedup();
        }
        culprits.sort_by(|a, b| {
            b.share
                .total_cmp(&a.share)
                .then_with(|| a.name.cmp(&b.name))
        });
        verdict.culprits = culprits;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::Verdict;
    use crate::config::{Config, Filter};
    use crate::testing::{rng, synthetic_run};

    #[test]
    fn classifies_library_frames() {
        for n in [
            "core::slice::memchr::memchr_aligned",
            "<core::str::iter::Split<char> as core::iter::traits::iterator::Iterator>::try_fold",
            "<alloc::vec::Vec<T> as core::ops::drop::Drop>::drop",
            "std::rt::lang_start",
            "__memcpy_avx_unaligned_erms",
            "memcmp",
            "__libc_start_main@@GLIBC_2.34",
            "[unknown]",
            "_int_malloc",
            "operator new",
        ] {
            assert!(is_library_frame(n), "{n}");
        }
        for n in [
            "logstat::field",
            "main",
            "hot_loop",
            "<logstat::Stats as core::fmt::Display>::fmt",
            "memory_pool::grow",
            "stream_parse",
        ] {
            assert!(!is_library_frame(n), "{n}");
        }
    }

    fn runs(stacks: &[(&str, f64)]) -> Vec<RunData> {
        let mut r = rng(7);
        (0..8)
            .map(|_| synthetic_run(&mut r, stacks, 1000.0, 0.01, 0.0))
            .collect()
    }

    fn analysed(base: &[RunData], head: &[RunData]) -> Verdict {
        let m = |r: &[RunData]| {
            r.iter()
                .map(|d| d.metrics(&Filter::default()))
                .collect::<Vec<_>>()
        };
        crate::analyze::analyze(&m(base), &m(head), &Config::default())
    }

    #[test]
    fn library_culprits_move_to_the_calling_function() {
        let base = runs(&[
            ("_start;main;parse;field", 0.05),
            ("_start;main;parse;field;core::slice::memchr", 0.5),
            ("_start;main;sum", 1.0),
        ]);
        let head = runs(&[
            ("_start;main;parse;field", 0.2),
            ("_start;main;parse;field;core::slice::memchr", 1.5),
            ("_start;main;sum", 1.0),
        ]);
        let mut v = analysed(&base, &head);
        assert!(v.culprits.iter().any(|c| c.name == "core::slice::memchr"));
        attribute_culprits(&mut v, &base, &head);
        assert!(!v.culprits.iter().any(|c| c.name == "core::slice::memchr"));
        let field = v.culprits.iter().find(|c| c.name == "field").unwrap();
        assert_eq!(field.via, vec!["core::slice::memchr".to_owned()]);
        // Its values now count the library time below it.
        assert!(field.base_median > 0.5 && field.head_median > 1.6);
        let total: f64 = v.culprits.iter().map(|c| c.share).sum();
        assert!((total - 1.0).abs() < 1e-9, "{total}");
        assert_eq!(v.culprits[0].name, "field");
    }

    #[test]
    fn shares_split_by_each_callers_growth() {
        let base = runs(&[
            ("main;a;core::fmt::write", 0.1),
            ("main;b;core::fmt::write", 0.1),
        ]);
        let head = runs(&[
            ("main;a;core::fmt::write", 0.4),
            ("main;b;core::fmt::write", 0.2),
        ]);
        let mut v = analysed(&base, &head);
        attribute_culprits(&mut v, &base, &head);
        let a = v.culprits.iter().find(|c| c.name == "a").unwrap();
        let b = v.culprits.iter().find(|c| c.name == "b").unwrap();
        assert!(
            (a.share / b.share - 3.0).abs() < 0.3,
            "{} {}",
            a.share,
            b.share
        );
    }

    #[test]
    fn callers_with_a_sliver_of_the_growth_are_not_blamed() {
        let base = runs(&[
            ("main;a;core::fmt::write", 0.5),
            ("main;b;core::fmt::write", 0.5),
        ]);
        let head = runs(&[
            ("main;a;core::fmt::write", 2.0),
            ("main;b;core::fmt::write", 0.52),
        ]);
        let mut v = analysed(&base, &head);
        attribute_culprits(&mut v, &base, &head);
        assert!(v.culprits.iter().any(|c| c.name == "a"));
        assert!(
            !v.culprits.iter().any(|c| c.name == "b"),
            "{:?}",
            v.culprits
        );
        let total: f64 = v.culprits.iter().map(|c| c.share).sum();
        assert!((total - 1.0).abs() < 1e-9, "{total}");
    }

    #[test]
    fn a_library_culprit_with_no_caller_in_the_program_stays() {
        let base = runs(&[("_start;__libc_start_main;core::slice::memchr", 1.0)]);
        let head = runs(&[("_start;__libc_start_main;core::slice::memchr", 2.0)]);
        let mut v = analysed(&base, &head);
        let before = v.culprits.clone();
        attribute_culprits(&mut v, &base, &head);
        assert_eq!(v.culprits, before);
    }

    #[test]
    fn user_culprits_are_left_alone() {
        let base = runs(&[("main;hot", 1.0), ("main;cold", 1.0)]);
        let head = runs(&[("main;hot", 2.0), ("main;cold", 1.0)]);
        let mut v = analysed(&base, &head);
        let before = v.culprits.clone();
        attribute_culprits(&mut v, &base, &head);
        assert_eq!(v.culprits, before);
        assert!(v.culprits[0].via.is_empty());
    }
}
