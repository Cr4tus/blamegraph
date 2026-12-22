<!-- blamegraph -->
### blamegraph: REGRESSION

Regression: 4 metric(s) got significantly worse.

**Likely culprits**

| Function | Metric | Base | Head | Change | Share of shift | Changed files |
|---|---|---:|---:|---:|---:|---|
| `app::hot_loop` | CPU (self) | 1.994 s | 2.945 s | +949.9 ms (+47.6%) | 100% | n/a |

<details><summary>All confirmed changes</summary>

| Function | Metric | Base median | Head median | Shift (CI) | q-value | Verdict |
|---|---|---:|---:|---:|---:|---|
| `main` | CPU (inclusive) | 4.808 s | 5.876 s | +995.5 ms [+877.4 ms, +1.131 s] | 0.0000 | regressed (callee-driven) |
| `<process>` | wall time | 4.809 s | 5.875 s | +994.8 ms [+860.5 ms, +1.131 s] | 0.0000 | regressed |
| `app::hot_loop` | CPU (self) | 1.994 s | 2.945 s | +949.9 ms [+848.8 ms, +1.024 s] | 0.0000 | regressed |
| `app::hot_loop` | CPU (inclusive) | 2.971 s | 3.927 s | +942.9 ms [+823.8 ms, +1.041 s] | 0.0000 | regressed |

</details>

<sub>10 base and 10 head runs, interleaved. 4 of 12 metrics passed the practical threshold and were tested; 0 of those looked large but were not statistically distinguishable from noise. Mann-Whitney U with Benjamini-Hochberg at FDR 0.05, 95% bootstrap interval, seed 1. Wall-time CV 2.4% base, 3.1% head.</sub>
