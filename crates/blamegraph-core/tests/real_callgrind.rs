//! Parses a callgrind profile written by real valgrind (3.19.0, Debian bookworm, aarch64) for
//! a statically linked C program: `main -> outer -> middle -> leaf` with `leaf` called with
//! 1000, 3000 and 500 loop iterations.

use blamegraph_core::callgrind::parse_callgrind;

#[test]
fn parses_a_real_callgrind_profile() {
    let p = parse_callgrind(include_str!("fixtures/callgrind-c.out")).unwrap();
    let leaf = p.self_ir["leaf"];
    // 4500 iterations of a 4-instruction loop body, plus call overhead.
    assert!((18_000.0..18_100.0).contains(&leaf), "{leaf}");
    // `leaf` calls nothing, so inclusive equals self.
    assert_eq!(p.inclusive_ir["leaf"], leaf);
    // Each caller's inclusive cost covers the callee.
    assert!(p.inclusive_ir["middle"] >= p.self_ir["middle"] + leaf * 0.8);
    assert!(p.inclusive_ir["outer"] > p.inclusive_ir["middle"]);
    assert!(p.inclusive_ir["main"] >= p.inclusive_ir["outer"]);
    assert!(!p.self_ir.keys().any(|k| k.contains('\'')));
}
