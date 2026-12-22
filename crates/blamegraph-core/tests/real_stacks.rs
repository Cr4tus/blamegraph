//! Stack quality on real `perf script` output (perf 6.1, Debian bookworm, aarch64, user-space
//! sampling of `cpu-clock`). `tests/stackbed/stackbed.c` of the CLI crate is built with and
//! without frame pointers and debug info and sampled with `--call-graph fp` and `dwarf`.
//! 30 samples of each run are stored; `make e2e` captures fresh ones and checks the same
//! classification.

use blamegraph_core::config::QualityConfig;
use blamegraph_core::perfscript::{ScriptOptions, parse_perf_script};
use blamegraph_core::stacks::{Grade, StackQuality, assess};

fn quality(text: &str) -> StackQuality {
    let cfg = QualityConfig {
        min_samples: 10,
        ..QualityConfig::default()
    };
    assess(&parse_perf_script(text, ScriptOptions::default()), &cfg)
}

macro_rules! fixture {
    ($name:literal) => {
        quality(include_str!(concat!("fixtures/stacks/", $name, ".txt")))
    };
}

#[test]
fn frame_pointers_give_complete_stacks_with_or_without_debug_info() {
    for q in [fixture!("fp-g-fp"), fixture!("fp-nog-fp")] {
        assert_eq!(q.grade, Grade::Good, "{q:?}");
        assert!(q.mean_depth >= 5.0, "{q:?}");
        assert!(q.advice().is_none());
    }
}

#[test]
fn omitted_frame_pointers_are_flagged_with_the_fix() {
    for q in [fixture!("nofp-g-fp"), fixture!("nofp-nog-fp")] {
        assert_eq!(q.grade, Grade::Poor, "{q:?}");
        assert!(q.truncated_share > 0.9, "{q:?}");
        let advice = q.advice().unwrap();
        assert!(advice.contains("-fno-omit-frame-pointer"), "{advice}");
        assert!(advice.contains("force-frame-pointers=yes"), "{advice}");
        assert!(advice.contains("dwarf"), "{advice}");
    }
}

#[test]
fn dwarf_mode_recovers_the_stacks() {
    for q in [fixture!("nofp-g-dwarf"), fixture!("nofp-nog-dwarf")] {
        assert_eq!(q.grade, Grade::Good, "{q:?}");
        assert!(q.mean_depth >= 5.0, "{q:?}");
    }
}

#[test]
fn dwarf_mode_names_the_whole_call_chain() {
    let f = parse_perf_script(
        include_str!("fixtures/stacks/nofp-g-dwarf.txt"),
        ScriptOptions::default(),
    );
    assert!(
        f.iter()
            .any(|(s, _)| s.ends_with("main;run;stage_a;stage_b;hot")),
        "{}",
        f.to_text()
    );
    let flat = parse_perf_script(
        include_str!("fixtures/stacks/nofp-g-fp.txt"),
        ScriptOptions::default(),
    );
    assert!(
        !flat.iter().any(|(s, _)| s.contains("stage_a")),
        "frame-pointer walk should lose stage_a"
    );
}
