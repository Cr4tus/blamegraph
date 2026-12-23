# Statistics

blamegraph decides whether a function regressed by comparing the per-run measurements of
the base and head versions. This page states exactly what is computed, what the guarantees
are and where they stop. The code is in `crates/blamegraph-core/src/stats.rs` and
`analyze.rs`.

## Unit of observation

One run of one version is one observation. For a metric such as "CPU self time of
`hot_loop`", a run contributes one number: the samples attributed to that function divided
by the sampling frequency. Base and head runs are interleaved (base, head, base, head, ...)
so that slow drift of the machine affects both groups alike. Samples inside a run are never
treated as independent observations, because they are strongly correlated.

A function that does not appear in a run has the value 0 in that run.

## Pipeline for one comparison

1. **Candidate selection (practical significance).** For every metric id the
   Hodges-Lehmann shift is computed (below). The id becomes a candidate only if the absolute
   shift is at least `min_abs` and the relative shift is at least `min_rel` of the base
   median. Thresholds are per metric family in `[thresholds.*]`. If the base median is zero
   the relative condition is considered met, so a new hot function can be flagged.
2. **Test.** Each candidate gets a two-sided Mann-Whitney U test.
3. **Multiple comparisons.** The raw p-values of all candidates are adjusted with
   Benjamini-Hochberg. A candidate is significant if its adjusted p-value (q-value) is at
   most `stats.fdr` (default 0.05).
4. **Interval.** For significant candidates a percentile bootstrap confidence interval of
   the shift is computed (default 95 percent, 2000 resamples, seeded).
5. **Decision.** A metric is **regressed** if it is significant, the shift is positive and
   the interval lies entirely above zero. It is **improved** if the shift is negative and
   the interval lies entirely below zero. Anything else that passed the practical
   threshold is a **fluctuation**.

The status is `regression` if at least one metric regressed. Every confirmed regression
requires both statistical and practical significance.

## Mann-Whitney U test

The statistic is `U = #{(x, y): x > y} + 0.5 * #{(x, y): x = y}` for the base sample `x` and
the head sample `y`. The two-sided p-value is the probability, under the hypothesis that both
samples come from the same distribution, of a U at least as far from `n*m/2` as observed.

* Without ties and with both samples at most 25 runs, the exact distribution of U is
  computed by the recurrence `f(n, m, u) = f(n-1, m, u-m) + f(n, m-1, u)`.
* With ties (common: a function absent in several runs is 0 in all of them) and a total of
  at most 250,000 label permutations, all permutations are enumerated using mid-ranks. This
  is exact for tied data.
* Otherwise a normal approximation with tie correction and continuity correction is used.

The report records which method produced each p-value.

With 5 runs per side the smallest possible two-sided p-value is `2/252 = 0.0079`; with 10
runs it is about `1e-5`. This is why the default is 10 runs and why the minimum is 5.

## Hodges-Lehmann shift and bootstrap interval

The shift is the median of all `n*m` differences `head_j - base_i`. It is robust to
outliers and has a direct meaning ("head is typically this much larger"). The interval
resamples both groups with replacement, recomputes the shift each time and takes the
`(1-c)/2` and `(1+c)/2` quantiles. Each metric uses its own RNG seeded from the global seed
and the metric id, so results do not depend on the order of metrics. The seed is printed in
every report; the same inputs and seed give byte-identical output.

## Multiple comparisons

A program has hundreds of functions, so some would look different by chance. The
Benjamini-Hochberg procedure controls the expected share of false discoveries among the
metrics reported as significant (the FDR) at `stats.fdr`. It is valid for independent tests
and for positively dependent ones; function times within one run are mostly positively
correlated.

The family of tests is the set of candidates from step 1, not all functions. This filter
looks at the effect size, not at p-values, and it keeps the correction from becoming
unreachably strict on programs with many functions. It is a data-dependent filter, so the
FDR guarantee is approximate rather than exact; the simulation tests below check the
practical behaviour.

## Inclusive and self time

`CPU (self)` counts samples where the function is the innermost frame. `CPU (inclusive)`
counts samples where the function appears anywhere in the stack (once per stack, even when
it recurses). For an inclusive regression, the change is **self-driven** if the function's
own regressed self-time shift is at least half of the inclusive shift, otherwise
**callee-driven**: look at the callees.

## Culprit ranking

Culprits are regressed self metrics (CPU self, allocated bytes, allocation count, lock
events). Each gets a share: its shift divided by the sum of all positive shifts of the same
metric kind among the tested candidates. They are sorted by share. With `--git-base` and
`--git-head`, each culprit lists changed files whose diff mentions the function's short name
or whose file name matches a segment of the function's path. This mapping is a heuristic.

### Library time is blamed on the caller

A slowdown in your code often appears as extra self time in the standard library or libc: a
helper that scans a line twice makes `memchr` and `str::split` slower. Those functions have the
largest shift, but they are not what you change. After the statistics, blamegraph moves each
regressed library culprit to its nearest caller that is not library code
(`crates/blamegraph-core/src/attribute.rs`). It looks at the stacks of the same runs, splits the
culprit's shift and share among the callers in proportion to how much each caller's cost through
that function grew, and lists the library functions under the caller as `via`. The caller's
base and head values then include the time spent in those library callees. Nothing is tested
again; the library function's regression was already confirmed.

Library code means the Rust and C++ standard libraries, glibc and the dynamic loader, judged by
name. Code of third-party crates counts as the program's own. A library culprit with no caller
in the program's own code, such as a regression in `main`'s startup, stays as it is. Long
generic argument lists are shortened to `<…>` in tables and terminal output; `verdict.json`
keeps the full names.

## Noise and the inconclusive state

Two conditions give status `inconclusive` (exit code 4):

* fewer than `stats.min_runs` runs in either group (default 5), or
* the coefficient of variation of wall time exceeds `stats.max_cv` (default 0.30) in either
  group **and** nothing was confirmed as regressed.

A confirmed regression is still reported when the machine is noisy, because the test already
accounts for the variance: noise makes detection harder, not a detection less valid. Too
few runs is always inconclusive, since the exact test cannot reach significance and a pass
would be misleading.

Wall time is the noise probe because it exists for every run regardless of the metrics
collected. A quiet wall clock does not prove that individual functions are quiet; the
per-function tests are what decide.

## Deterministic metrics

Instruction counts from callgrind do not vary the way timings do. The same binary gives the
same count up to small environment effects (address-space layout, environment size, which
changes a few instructions in the dynamic loader). With variance near zero:

* the Mann-Whitney test has no power at small run counts (3 versus 3 can never give a
  two-sided p below 0.1) and is degenerate when all values tie;
* any relative threshold would be crossed by a one-instruction difference if the base value
  were small.

So when `run.metrics = ["instructions"]` and `run.instructions_source = "callgrind"`
(`Config::deterministic_only`), `instr_self` and `instr_inclusive` are decided by an
effect-size rule instead of the rank test:

1. The Hodges-Lehmann shift must pass the practical threshold (`thresholds.instructions`,
   default 1% and 100,000 instructions) and be at least `stats.noise_floor` (default 0.2%)
   of the base median. The floor is the allowance for environment jitter.
2. The two groups must be **completely separated**: every head value above every base value
   (regression) or below (improvement). Any overlap is a fluctuation, so jitter wider than
   the effect cannot cause a regression.
3. The reported p-value is the exact permutation p of complete separation,
   `2 / C(n+m, n)` (0.1 for 3 and 3, 0.0079 for 5 and 5). It is informational; the rule
   above decides. The interval is the exact range of head-minus-base differences, not a
   bootstrap.

`stats.min_runs_deterministic` (default 3) replaces `stats.min_runs`. Wall time is ignored
(it is not measured under callgrind) and so is the wall-time noise check. Behaviour is
checked by `crates/blamegraph-core/tests/deterministic.rs`: zero variance finds 3% and 5%
effects with 3 runs; 200 A/A comparisons with 0.05% jitter produce no regression; 100
comparisons of a 3% regression with the same jitter find it every time; overlapping groups,
shifts below the noise floor, and too few runs do not regress.

Instruction counts from `perf` sampling are not deterministic (sample placement varies), so
they use the normal pipeline above.

## What the tests verify

* `stats.rs` unit tests check the normal CDF against table values, the exact U
  distribution against hand-counted combinatorics (3 vs 3 gives p = 0.1; 5 vs 5 gives
  2/252; 4 vs 4 with U = 3 gives 0.2 using the counts 1,1,2,3,5,3,2,1,1 out of 70, as
  tabulated in Siegel and Castellan, *Nonparametric Statistics for the Behavioral
  Sciences*), and Benjamini-Hochberg against the worked example of Benjamini and Hochberg
  (1995), where four of fifteen hypotheses are rejected at q = 0.05. These reference values
  come from published sources and exact counting. scipy and R were not available when the
  tests were written, so they were not cross-checked against those programs.
* `tests/properties.rs` (proptest) checks that p-values are in `[0, 1]`, symmetric under
  swapping the samples and invariant under positive scaling and shifting; that the
  Hodges-Lehmann shift is equivariant; that identical groups are never flagged; that BH
  q-values never fall below raw p-values and preserve order.
* `tests/simulation.rs` runs seeded Monte-Carlo comparisons with log-normal noise (5 percent
  per function, 3 percent shared machine drift). In 400 A/A comparisons of 10 runs against 10
  runs over six functions, the share flagged as a regression is checked to be at most 6
  percent (observed: 0.25 percent, because the practical thresholds remove most chance
  differences). A 20 percent slowdown of one function is detected in 100 of 100 trials with
  10 runs per side, and a 15 percent slowdown in 99 of 100 trials with 20 runs. A 5 percent
  slowdown, below the 10 percent CPU threshold, is flagged in at most 2 of 100 trials.

## Limits

* The simulated false-positive and power figures apply to the simulated noise model, not to
  your machine. Real measurements on GitHub-hosted runners are in
  [calibration.md](calibration.md); they cover a CPU-bound testbed only. Measure your own A/A noise (run `gate` with the same command as base and head).
* Mann-Whitney assumes the runs are independent. Interleaving reduces drift but cannot
  remove shared-runner noise that lasts longer than a run.
* Sampling profilers have sampling error. A function with few samples per run has a noisy
  estimate; the thresholds `min_abs` and `min_rel` exist for that reason.
* Changes smaller than the practical thresholds are deliberately invisible.
