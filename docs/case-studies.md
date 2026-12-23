# Case studies: real upstream changes

Does blamegraph find real slowdowns in code it has never seen, and does it name the right
function? These runs replay two performance commits of open-source crates. Each is replayed in
both directions: the commit that made the code faster, played backwards, is a real regression,
and played forwards it must not be flagged.

Setup: Podman container on an `aarch64` Linux VM, `perf` with software events (`cpu-clock`),
frame pointers on, `debug = 1`, 12 runs per side, metric `cpu`, default thresholds. The driver
programs and the script are in `examples/case-studies/`. The date of the runs is 2026-12-23.

| Case | Direction | Result |
|---|---|---|
| `aho-corasick` `0c3802f` "dfa: fix performance bug when building a DFA" | fixed to buggy | **Regression**, 10 metrics. `aho_corasick::dfa::Builder::build_from_noncontiguous` self time 24.0 ms to 325.3 ms, 100% of the shift, mapped to `src/dfa.rs`. |
| same | buggy to fixed | Pass, 10 metrics improved. |
| `itoa` `51f3f12` "perf: Optimize udivmod_1e19 function" | optimized to previous | **Regression**, 9 metrics. Blamed on `drv::main` (the driver) 37.0 ms to 409.9 ms, no file mapped. |
| same | previous to optimized | Pass, 9 metrics improved. |

What the results show:

* **`aho-corasick`** is a documented regression: the commit message says the DFA builder
  followed DEAD to DEAD transitions over and over. blamegraph named the function that the commit
  changed and the file it changed, from profiles alone, with a 13-fold slowdown.
* **`itoa`** was detected (an 11-fold slowdown), but the culprit is the driver's `main`. The
  integer formatting is inlined into it, so no frame of the `itoa` crate exists to blame, and the
  changed file `src/udiv128.rs` cannot be mapped. When a library is inlined into the caller,
  blamegraph blames the caller. Building with inlining of the library disabled would show it.
* **Both improvements** were passed and reported as improved. No false alarm in the reverse
  direction.

Caveats:

* Two pairs of commits are a demonstration, not a measurement of how often blamegraph finds the
  right function.
* The first `aho-corasick` workload (random letters, default matching) did not trigger the bug:
  both versions took the same time and blamegraph correctly reported a pass. The bug needs
  leftmost-first matching with byte classes off. The workload was changed after seeing that, and
  a direct timing check showed a 7 to 8-fold difference before the gate was run.
* The gate run on that first workload was also marked inconclusive, because one run of the fast
  version was an outlier (variation of 82 percent against the limit of 30 percent).
* The driver programs are mine. The crate commits are upstream's.

To repeat a run, see `examples/case-studies/run-case.sh`: it expects the crates cloned next to
the driver templates and a built `blamegraph`.
