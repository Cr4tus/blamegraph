//! Call-stack quality: can the sampled stacks support function-level blame?
//!
//! Release builds often omit frame pointers, so `perf` (in `fp` mode) records stacks that are
//! one frame deep, cut off in the middle of the program, or full of `[unknown]`. Every
//! per-function number is then wrong without any error. This module measures how many samples
//! look unusable and says how to fix the build or the collection mode.

use serde::{Deserialize, Serialize};

use crate::analyze::{Status, Verdict};
use crate::config::QualityConfig;
use crate::folded::Folded;

/// Functions that normally sit at the bottom of a complete user-space stack.
const ROOT_NAMES: &[&str] = &[
    "_start",
    "main",
    "start_thread",
    "thread_start",
    "clone",
    "clone3",
    "__clone",
    "__clone3",
    "__libc_start_main",
    "__libc_start_call_main",
    "_dl_start",
    "_dl_start_user",
    "__libc_start_main_impl",
    "__start",
];

/// Prefixes of root frames: runtime entry points of Rust (`std::rt::`, `std::sys::`) and
/// glibc.
const ROOT_PREFIXES: &[&str] = &["std::rt::", "std::sys::", "__libc_start", "_dl_"];

/// Bottom frames of the main thread. A stack that ends here must also contain `main`: when
/// frame pointers are missing the walk often jumps over the program's own frames and lands
/// in `__libc_start_main` and `_start` with `main`, and everything below it, lost.
const PROCESS_ROOTS: &[&str] = &["_start", "_dl_start", "_dl_start_user", "__start"];

fn is_process_root(name: &str) -> bool {
    PROCESS_ROOTS.contains(&name) || name.starts_with("__libc_start")
}

/// Whether a stack, listed from the outermost frame to the innermost, looks complete.
pub fn is_complete(frames: &[&str]) -> bool {
    match frames.first() {
        Some(root) if is_process_root(root) => frames.contains(&"main"),
        Some(root) => is_root_frame(root),
        None => false,
    }
}

/// Whether a bottom frame looks like a real program or thread entry point.
pub fn is_root_frame(name: &str) -> bool {
    ROOT_NAMES.contains(&name)
        || ROOT_PREFIXES.iter().any(|p| name.starts_with(p))
        || name.contains("thread_start")
        || name.contains("lang_start")
}

/// How usable the stacks are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    /// Stacks look complete.
    Good,
    /// A noticeable share of samples is unusable.
    Degraded,
    /// Most samples are unusable; per-function results cannot be trusted.
    Poor,
    /// Too few samples to judge.
    Insufficient,
}

/// Measurements over a set of samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackQuality {
    /// Samples examined.
    pub samples: u64,
    /// Mean number of frames per sample.
    pub mean_depth: f64,
    /// Share of samples with a single frame.
    pub depth1_share: f64,
    /// Share of samples whose innermost frame is `[unknown]`.
    pub unknown_leaf_share: f64,
    /// Share of all frames that are `[unknown]`.
    pub unknown_frame_share: f64,
    /// Share of samples whose outermost frame is not a program or thread entry point, so the
    /// chain was cut off.
    pub truncated_share: f64,
    /// Share of samples that are one frame deep or cut off, or all samples with an unknown
    /// innermost frame when they are most of the profile.
    pub bad_share: f64,
    /// Overall grade.
    pub grade: Grade,
}

/// Share of samples with an unknown leaf above which the profile cannot name functions, even
/// when the chains are complete: most of the time would be blamed on `[unknown]`.
const UNKNOWN_LEAF_LIMIT: f64 = 0.5;

/// Measures the stacks of a profile.
pub fn assess(folded: &Folded, cfg: &QualityConfig) -> StackQuality {
    let (mut samples, mut frames, mut unknown_frames) = (0u64, 0u64, 0u64);
    let (mut d1, mut unk_leaf, mut trunc, mut bad) = (0u64, 0u64, 0u64, 0u64);
    for (stack, w) in folded.iter() {
        let parts: Vec<&str> = stack.split(';').collect();
        samples += w;
        frames += w * parts.len() as u64;
        unknown_frames += w * parts.iter().filter(|p| **p == "[unknown]").count() as u64;
        let shallow = parts.len() == 1;
        let leaf_unknown = parts.last() == Some(&"[unknown]");
        let cut = !is_complete(&parts);
        d1 += u64::from(shallow) * w;
        unk_leaf += u64::from(leaf_unknown) * w;
        trunc += u64::from(cut) * w;
        // An unknown leaf under a complete chain is a missing symbol, not a broken stack: the
        // walk reached `main`, so the caller is right. This is typical of libc internals and
        // of the prebuilt Rust standard library. It only counts when it is most of the profile.
        bad += u64::from(shallow || cut) * w;
    }
    let share = |n: u64| {
        if samples == 0 {
            0.0
        } else {
            n as f64 / samples as f64
        }
    };
    let unknown_leaf = share(unk_leaf);
    let bad_share = if unknown_leaf > UNKNOWN_LEAF_LIMIT {
        share(bad).max(unknown_leaf)
    } else {
        share(bad)
    };
    let grade = if samples < cfg.min_samples {
        Grade::Insufficient
    } else if bad_share > cfg.max_bad_share {
        Grade::Poor
    } else if bad_share > cfg.warn_bad_share {
        Grade::Degraded
    } else {
        Grade::Good
    };
    StackQuality {
        samples,
        mean_depth: if samples == 0 {
            0.0
        } else {
            frames as f64 / samples as f64
        },
        depth1_share: share(d1),
        unknown_leaf_share: unknown_leaf,
        unknown_frame_share: if frames == 0 {
            0.0
        } else {
            unknown_frames as f64 / frames as f64
        },
        truncated_share: share(trunc),
        bad_share,
        grade,
    }
}

impl StackQuality {
    /// A mild remark for samples that sit in code without symbols while their call chains are
    /// fine, or `None`. Their time is shown under `[unknown]`.
    pub fn note(&self) -> Option<String> {
        (self.unknown_leaf_share > 0.1 && self.unknown_leaf_share <= UNKNOWN_LEAF_LIMIT).then(
            || {
                format!(
                    "{:.0}% of the CPU samples are in code without symbols, for example system \
                 libraries, and are listed under [unknown]. Their call chains are complete, so \
                 the callers are still right.",
                    self.unknown_leaf_share * 100.0
                )
            },
        )
    }

    /// Human-readable warning with the exact fixes, or `None` for good stacks.
    pub fn advice(&self) -> Option<String> {
        if matches!(self.grade, Grade::Good | Grade::Insufficient) {
            return None;
        }
        let mut why = Vec::new();
        if self.depth1_share > 0.2 {
            why.push(format!(
                "{:.0}% of samples have a single frame",
                self.depth1_share * 100.0
            ));
        }
        if self.unknown_leaf_share > UNKNOWN_LEAF_LIMIT {
            why.push(format!(
                "{:.0}% of samples start in an unknown function",
                self.unknown_leaf_share * 100.0
            ));
        }
        if self.truncated_share > 0.2 {
            why.push(format!(
                "{:.0}% of stacks stop before reaching main or a thread entry point",
                self.truncated_share * 100.0
            ));
        }
        if why.is_empty() {
            why.push(format!(
                "{:.0}% of samples look unusable",
                self.bad_share * 100.0
            ));
        }
        let verdict = if self.grade == Grade::Poor {
            "Call stacks are unusable"
        } else {
            "Call stacks are partly unusable"
        };
        Some(format!(
            "{verdict} ({}); function-level blame may be wrong. Fix one of: build with frame \
             pointers (Rust: RUSTFLAGS=\"-C force-frame-pointers=yes\"; C and C++: \
             -fno-omit-frame-pointer) and debug info (Rust: debug = 1 in the profile; C: -g); \
             or set run.call_graph = \"dwarf\" (raise run.dwarf_stack_bytes for deep stacks); \
             or run.call_graph = \"auto\". Run `blamegraph doctor` to check the binary.",
            why.join(", ")
        ))
    }
}

/// Records the stack quality in the verdict. Poor stacks add a warning with the fix and, with
/// `quality.action = "inconclusive"`, turn a pass into an inconclusive result: a pass built on
/// wrong stacks is not evidence. A confirmed regression is never hidden.
pub fn apply_quality(verdict: &mut Verdict, quality: StackQuality, cfg: &QualityConfig) {
    if let Some(a) = quality.advice() {
        verdict.warnings.push(a);
    } else if let Some(n) = quality.note() {
        verdict.notes.push(n);
    }
    if quality.grade == Grade::Poor
        && cfg.action == "inconclusive"
        && verdict.status == Status::Pass
    {
        verdict.status = Status::Inconclusive;
        verdict.summary = format!(
            "Inconclusive: {:.0}% of the CPU samples have unusable call stacks, so a pass cannot \
             be trusted. See the warning for the fix.",
            quality.bad_share * 100.0
        );
    }
    verdict.stack_quality = Some(quality);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str) -> StackQuality {
        assess(&Folded::parse(text).unwrap(), &QualityConfig::default())
    }

    #[test]
    fn complete_stacks_are_good() {
        let r = q("_start;main;a;b 60\n_start;main;c 40\n");
        assert_eq!(r.grade, Grade::Good);
        assert_eq!(r.bad_share, 0.0);
        assert!(r.advice().is_none());
        assert!((r.mean_depth - 3.6).abs() < 1e-9);
    }

    #[test]
    fn flat_stacks_are_poor() {
        let r = q("hot_loop 90\nmain;x 10\n");
        assert_eq!(r.grade, Grade::Poor);
        assert!((r.depth1_share - 0.9).abs() < 1e-9);
        let a = r.advice().unwrap();
        assert!(a.contains("force-frame-pointers=yes"));
        assert!(a.contains("-fno-omit-frame-pointer"));
        assert!(a.contains("dwarf"));
    }

    #[test]
    fn truncated_chains_are_counted() {
        let r = q("parse;hot_loop 80\nmain;a;b 20\n");
        assert!((r.truncated_share - 0.8).abs() < 1e-9);
        assert_eq!(r.grade, Grade::Poor);
    }

    #[test]
    fn unknown_frames_are_counted() {
        // Most of the profile has no symbol at the leaf, so functions cannot be named.
        let r = q("main;a;[unknown] 70\nmain;b 30\n");
        assert!((r.unknown_leaf_share - 0.7).abs() < 1e-9);
        assert!((r.unknown_frame_share - 70.0 * 1.0 / (70.0 * 3.0 + 60.0)).abs() < 1e-9);
        assert_eq!(r.grade, Grade::Poor);
        assert!(r.advice().unwrap().contains("start in an unknown function"));
    }

    #[test]
    fn a_minority_of_unknown_leaves_under_complete_chains_is_only_a_note() {
        // Shape of a Rust program on a hosted runner: libc internals have no symbol, and the
        // chains above them reach `main`. This used to grade the profile as degraded.
        let r = q("_start;main;a;[unknown] 20\n_start;main;a;b 50\n_start;main;c 30\n");
        assert!((r.unknown_leaf_share - 0.2).abs() < 1e-9);
        assert_eq!(r.bad_share, 0.0);
        assert_eq!(r.grade, Grade::Good);
        assert!(r.advice().is_none());
        assert!(r.note().unwrap().contains("20%"));
        let mut v = passing_verdict();
        apply_quality(&mut v, r, &QualityConfig::default());
        assert_eq!(v.status, Status::Pass);
        assert!(v.warnings.is_empty());
        assert_eq!(v.notes.len(), 1);
    }

    #[test]
    fn unknown_leaves_with_cut_chains_still_count() {
        let r = q("a;[unknown] 40\n_start;main;x 60\n");
        assert!((r.truncated_share - 0.4).abs() < 1e-9);
        assert!((r.bad_share - 0.4).abs() < 1e-9);
        assert_eq!(r.grade, Grade::Degraded);
    }

    #[test]
    fn degraded_between_thresholds() {
        let r = q("main;a;b 70\nhot 30\n");
        assert_eq!(r.grade, Grade::Degraded);
        assert!(r.advice().unwrap().contains("partly unusable"));
    }

    #[test]
    fn few_samples_are_insufficient_and_empty_is_safe() {
        assert_eq!(q("hot 5\n").grade, Grade::Insufficient);
        let e = assess(&Folded::new(), &QualityConfig::default());
        assert_eq!(e.grade, Grade::Insufficient);
        assert_eq!(e.bad_share, 0.0);
    }

    fn passing_verdict() -> Verdict {
        use crate::config::{Config, Filter};
        use crate::testing::{rng, synthetic_run};
        let mut r = rng(3);
        let runs: Vec<_> = (0..6)
            .map(|_| {
                synthetic_run(&mut r, &[("main;a", 1.0)], 1000.0, 0.01, 0.0)
                    .metrics(&Filter::default())
            })
            .collect();
        crate::analyze::analyze(&runs, &runs, &Config::default())
    }

    #[test]
    fn poor_stacks_turn_a_pass_inconclusive() {
        let cfg = QualityConfig::default();
        let mut v = passing_verdict();
        assert_eq!(v.status, Status::Pass);
        apply_quality(&mut v, q("hot 100\n"), &cfg);
        assert_eq!(v.status, Status::Inconclusive);
        assert_eq!(v.warnings.len(), 1);
        assert!(v.summary.contains("unusable call stacks"));
    }

    #[test]
    fn warn_action_and_good_stacks_keep_the_pass() {
        let mut cfg = QualityConfig::default();
        let mut v = passing_verdict();
        apply_quality(&mut v, q("_start;main;a 100\n"), &cfg);
        assert_eq!(v.status, Status::Pass);
        assert!(v.warnings.is_empty());
        cfg.action = "warn".into();
        let mut v = passing_verdict();
        apply_quality(&mut v, q("hot 100\n"), &cfg);
        assert_eq!(v.status, Status::Pass);
        assert_eq!(v.warnings.len(), 1);
    }

    #[test]
    fn a_regression_is_never_hidden() {
        let mut v = passing_verdict();
        v.status = Status::Regression;
        apply_quality(&mut v, q("hot 100\n"), &QualityConfig::default());
        assert_eq!(v.status, Status::Regression);
    }

    #[test]
    fn a_walk_that_skips_main_is_truncated() {
        // Real shape from a build without frame pointers: the frames between `stage_b` and
        // `__libc_start_main` are missing, but the stack still ends in `_start`.
        let r = q("_start;__libc_start_main@@GLIBC_2.34;stage_b;hot 100\n");
        assert_eq!(r.grade, Grade::Poor);
        assert!((r.truncated_share - 1.0).abs() < 1e-9);
        assert!(is_complete(&["_start", "__libc_start_main", "main", "run"]));
        assert!(is_complete(&["start_thread", "worker"]));
        assert!(!is_complete(&[]));
    }

    #[test]
    fn recognises_roots() {
        for r in [
            "main",
            "_start",
            "start_thread",
            "std::rt::lang_start",
            "std::sys::thread::unix::Thread::new::thread_start",
            "__libc_start_call_main",
            "clone3",
        ] {
            assert!(is_root_frame(r), "{r}");
        }
        assert!(!is_root_frame("hot_loop"));
        assert!(!is_root_frame("[unknown]"));
    }
}
