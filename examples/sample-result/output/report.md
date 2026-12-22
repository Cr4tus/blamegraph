<!-- blamegraph -->
### blamegraph: REGRESSION

Regression: 10 metric(s) got significantly worse.

**Likely culprits**

| Function | Metric | Base | Head | Change | Share of shift | Changed files |
|---|---|---:|---:|---:|---:|---|
| `testbed::hot_loop` | CPU (self) | 235.2 ms | 375.4 ms | +140.1 ms (+59.6%) | 100% | n/a |

<details><summary>All confirmed changes</summary>

| Function | Metric | Base median | Head median | Shift (CI) | q-value | Verdict |
|---|---|---:|---:|---:|---:|---|
| `<process>` | wall time | 387.0 ms | 527.6 ms | +140.7 ms [+135.7 ms, +142.5 ms] | 0.0000 | regressed |
| `__libc_start_main` | CPU (inclusive) | 328.3 ms | 468.5 ms | +140.1 ms [+140.1 ms, +141.1 ms] | 0.0000 | regressed (callee-driven) |
| `_start` | CPU (inclusive) | 328.3 ms | 468.5 ms | +140.1 ms [+140.1 ms, +141.1 ms] | 0.0000 | regressed (callee-driven) |
| `main` | CPU (inclusive) | 328.3 ms | 468.5 ms | +140.1 ms [+140.1 ms, +140.6 ms] | 0.0000 | regressed (callee-driven) |
| `std::rt::lang_start::<()>::{closure#0}` | CPU (inclusive) | 328.3 ms | 468.5 ms | +140.1 ms [+140.1 ms, +140.6 ms] | 0.0000 | regressed (callee-driven) |
| `std::rt::lang_start_internal` | CPU (inclusive) | 328.3 ms | 468.5 ms | +140.1 ms [+140.1 ms, +140.6 ms] | 0.0000 | regressed (callee-driven) |
| `std::sys::backtrace::__rust_begin_short_backtrace::<fn(), ()>` | CPU (inclusive) | 328.3 ms | 468.5 ms | +140.1 ms [+140.1 ms, +141.1 ms] | 0.0000 | regressed (callee-driven) |
| `testbed::main` | CPU (inclusive) | 328.3 ms | 468.5 ms | +140.1 ms [+140.1 ms, +140.1 ms] | 0.0000 | regressed (callee-driven) |
| `testbed::hot_loop` | CPU (self) | 235.2 ms | 375.4 ms | +140.1 ms [+140.1 ms, +141.1 ms] | 0.0000 | regressed |
| `testbed::hot_loop` | CPU (inclusive) | 235.2 ms | 375.4 ms | +140.1 ms [+140.1 ms, +141.1 ms] | 0.0000 | regressed |

</details>

<sub>10 base and 10 head runs, interleaved. 10 of 34 metrics passed the practical threshold and were tested; 0 of those looked large but were not statistically distinguishable from noise. Mann-Whitney U with Benjamini-Hochberg at FDR 0.05, 95% bootstrap interval, seed 1. Wall-time CV 4.9% base, 0.7% head.</sub>
