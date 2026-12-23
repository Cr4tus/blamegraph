//! Rank-based statistics used to compare two groups of runs.
//!
//! Every function treats each run as one observation. See `docs/statistics.md` for the
//! rationale and the exact definitions.

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

/// Largest group size for which the exact tie-free U distribution is computed.
const EXACT_MAX_N: usize = 25;
/// Largest number of label permutations enumerated when the data contain ties.
const EXACT_MAX_PERMUTATIONS: f64 = 250_000.0;

/// How a Mann-Whitney p-value was computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PValueMethod {
    /// Exact distribution of U without ties.
    Exact,
    /// Exhaustive enumeration of label permutations; handles ties exactly.
    Permutation,
    /// Normal approximation with tie and continuity correction.
    Normal,
}

/// Result of a two-sided Mann-Whitney U test.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MannWhitney {
    /// U statistic of the first sample: pairs where `x > y`, ties counting one half.
    pub u: f64,
    /// Two-sided p-value in `[0, 1]`.
    pub p: f64,
    /// Method that produced `p`.
    pub method: PValueMethod,
}

/// Two-sided exact permutation p-value when the `n` base and `m` head observations are fully
/// separated: `2 / C(n + m, n)`, capped at 1.
pub fn exact_separation_p(n: usize, m: usize) -> f64 {
    let k = n.min(m);
    let mut c = 1.0_f64;
    for i in 0..k {
        c = c * (n + m - i) as f64 / (i + 1) as f64;
    }
    (2.0 / c).min(1.0)
}

/// Median of a slice. Returns `NaN` for an empty slice.
pub fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    median_sorted(&v)
}

fn median_sorted(v: &[f64]) -> f64 {
    match v.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// Arithmetic mean. Returns `NaN` for an empty slice.
pub fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

/// Sample standard deviation (n - 1 denominator). Returns 0 for fewer than two values.
pub fn std_dev(values: &[f64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let m = mean(values);
    let ss: f64 = values.iter().map(|v| (v - m) * (v - m)).sum();
    (ss / (values.len() - 1) as f64).sqrt()
}

/// Coefficient of variation (`std_dev / mean`). Returns 0 when the mean is 0.
pub fn coefficient_of_variation(values: &[f64]) -> f64 {
    let m = mean(values);
    if m == 0.0 || m.is_nan() {
        0.0
    } else {
        std_dev(values) / m.abs()
    }
}

/// Linear-interpolated quantile (`q` in `[0, 1]`) of a sorted slice.
fn quantile_sorted(v: &[f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let pos = q.clamp(0.0, 1.0) * (v.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    v[lo] + (v[hi] - v[lo]) * (pos - lo as f64)
}

/// Complementary error function, accurate to about 1e-15.
pub fn erfc(x: f64) -> f64 {
    if x < 0.0 {
        return 2.0 - erfc(-x);
    }
    if x < 2.5 {
        // Maclaurin series of erf; stable for small x.
        let mut term = x;
        let mut sum = x;
        let x2 = x * x;
        let mut n = 0.0;
        while term.abs() > 1e-17 * sum.abs() {
            n += 1.0;
            term *= -x2 / n;
            sum += term / (2.0 * n + 1.0);
        }
        1.0 - 2.0 / std::f64::consts::PI.sqrt() * sum
    } else {
        // Continued fraction (Lentz) for erfc, stable for large x.
        let x2 = x * x;
        let mut f = x;
        let tiny = 1e-300;
        let mut c = x;
        let mut d = 0.0;
        for k in 1..200 {
            let a = k as f64 / 2.0;
            d = x + a * d;
            d = if d == 0.0 { tiny } else { d };
            c = x + a / c;
            c = if c == 0.0 { tiny } else { c };
            d = 1.0 / d;
            let delta = c * d;
            f *= delta;
            if (delta - 1.0).abs() < 1e-16 {
                break;
            }
        }
        (-x2).exp() / (f * std::f64::consts::PI.sqrt())
    }
}

/// Standard normal cumulative distribution function.
pub fn normal_cdf(z: f64) -> f64 {
    0.5 * erfc(-z / std::f64::consts::SQRT_2)
}

/// Two-sided Mann-Whitney U test of `x` against `y`.
///
/// Uses the exact U distribution for small tie-free samples, exhaustive permutation for small
/// samples with ties, and a tie-corrected normal approximation otherwise. Non-finite values
/// are not allowed. Empty samples give `p = 1`.
///
/// ```
/// use blamegraph_core::stats::mann_whitney;
///
/// // Fully separated samples of five: p = 2 / C(10, 5).
/// let r = mann_whitney(&[1., 2., 3., 4., 5.], &[6., 7., 8., 9., 10.]);
/// assert!((r.p - 2.0 / 252.0).abs() < 1e-12);
/// ```
pub fn mann_whitney(x: &[f64], y: &[f64]) -> MannWhitney {
    let (n, m) = (x.len(), y.len());
    if n == 0 || m == 0 {
        return MannWhitney {
            u: 0.0,
            p: 1.0,
            method: PValueMethod::Exact,
        };
    }
    let mut all: Vec<(f64, bool)> = x.iter().map(|&v| (v, true)).collect();
    all.extend(y.iter().map(|&v| (v, false)));
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Midranks and tie groups.
    let total = all.len();
    let mut ranks = vec![0.0; total];
    let mut tie_sizes = Vec::new();
    let mut i = 0;
    while i < total {
        let mut j = i;
        while j + 1 < total && all[j + 1].0 == all[i].0 {
            j += 1;
        }
        let r = (i + j) as f64 / 2.0 + 1.0;
        ranks[i..=j].fill(r);
        tie_sizes.push(j - i + 1);
        i = j + 1;
    }
    let rank_sum_x: f64 = all
        .iter()
        .zip(&ranks)
        .filter(|(v, _)| v.1)
        .map(|(_, r)| *r)
        .sum();
    let nf = n as f64;
    let mf = m as f64;
    let u = rank_sum_x - nf * (nf + 1.0) / 2.0;
    let mu = nf * mf / 2.0;
    let has_ties = tie_sizes.iter().any(|&t| t > 1);

    if !has_ties && n <= EXACT_MAX_N && m <= EXACT_MAX_N {
        let p = exact_p(n, m, u);
        return MannWhitney {
            u,
            p,
            method: PValueMethod::Exact,
        };
    }
    if has_ties && binomial(total, n) <= EXACT_MAX_PERMUTATIONS {
        let p = permutation_p(&ranks, n, u, mu);
        return MannWhitney {
            u,
            p,
            method: PValueMethod::Permutation,
        };
    }
    // Normal approximation with tie correction.
    let tie_term: f64 = tie_sizes
        .iter()
        .map(|&t| (t as f64).powi(3) - t as f64)
        .sum();
    let big_n = nf + mf;
    let var = nf * mf / 12.0 * ((big_n + 1.0) - tie_term / (big_n * (big_n - 1.0)));
    let p = if var <= 0.0 {
        1.0
    } else {
        let diff = (u - mu).abs();
        let z = (diff - 0.5).max(0.0) / var.sqrt();
        (2.0 * (1.0 - normal_cdf(z))).clamp(0.0, 1.0)
    };
    MannWhitney {
        u,
        p,
        method: PValueMethod::Normal,
    }
}

fn binomial(n: usize, k: usize) -> f64 {
    let k = k.min(n - k.min(n));
    let mut r = 1.0_f64;
    for i in 0..k {
        r = r * (n - i) as f64 / (i + 1) as f64;
    }
    r
}

/// Exact two-sided p-value for tie-free samples via the recurrence
/// `f(n, m, u) = f(n-1, m, u-m) + f(n, m-1, u)`.
fn exact_p(n: usize, m: usize, u: f64) -> f64 {
    // dist[i][j] holds counts of each U value for sample sizes (i, j).
    let mut dist: Vec<Vec<Vec<f64>>> = vec![vec![Vec::new(); m + 1]; n + 1];
    for i in 0..=n {
        for j in 0..=m {
            let size = i * j + 1;
            let mut v = vec![0.0; size];
            if i == 0 || j == 0 {
                v[0] = 1.0;
            } else {
                for (k, slot) in v.iter_mut().enumerate() {
                    let a = if k >= j {
                        dist[i - 1][j].get(k - j).copied().unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    let b = dist[i][j - 1].get(k).copied().unwrap_or(0.0);
                    *slot = a + b;
                }
            }
            dist[i][j] = v;
        }
    }
    let counts = &dist[n][m];
    let total: f64 = counts.iter().sum();
    let mu = (n * m) as f64 / 2.0;
    let obs = (u - mu).abs();
    let tail: f64 = counts
        .iter()
        .enumerate()
        .filter(|(k, _)| ((*k as f64) - mu).abs() >= obs - 1e-9)
        .map(|(_, c)| *c)
        .sum();
    (tail / total).clamp(0.0, 1.0)
}

/// Exhaustive permutation p-value: fraction of label assignments whose |U - mu| is at least
/// the observed value.
fn permutation_p(ranks: &[f64], n: usize, u_obs: f64, mu: f64) -> f64 {
    let obs = (u_obs - mu).abs();
    let base = (n * (n + 1)) as f64 / 2.0;
    let mut hits = 0.0;
    let mut count = 0.0;
    fn rec(
        ranks: &[f64],
        start: usize,
        left: usize,
        sum: f64,
        ctx: &(f64, f64, f64),
        hits: &mut f64,
        count: &mut f64,
    ) {
        if left == 0 {
            let u = sum - ctx.0;
            *count += 1.0;
            if (u - ctx.1).abs() >= ctx.2 - 1e-9 {
                *hits += 1.0;
            }
            return;
        }
        for i in start..=(ranks.len() - left) {
            rec(ranks, i + 1, left - 1, sum + ranks[i], ctx, hits, count);
        }
    }
    rec(ranks, 0, n, 0.0, &(base, mu, obs), &mut hits, &mut count);
    (hits / count).clamp(0.0, 1.0)
}

/// Hodges-Lehmann estimate of the shift from `base` to `head`: the median of all pairwise
/// differences `head_j - base_i`. Positive means `head` is larger.
pub fn hodges_lehmann(base: &[f64], head: &[f64]) -> f64 {
    let mut d = Vec::new();
    hodges_lehmann_with(base, head, &mut d)
}

/// [`hodges_lehmann`] with a caller-owned scratch buffer, and a selection instead of a full
/// sort to find the median.
fn hodges_lehmann_with(base: &[f64], head: &[f64], d: &mut Vec<f64>) -> f64 {
    if base.is_empty() || head.is_empty() {
        return f64::NAN;
    }
    d.clear();
    for b in base {
        for h in head {
            d.push(h - b);
        }
    }
    let n = d.len();
    let (lower, mid, _) = d.select_nth_unstable_by(n / 2, f64::total_cmp);
    if n % 2 == 1 {
        *mid
    } else {
        let lo = lower.iter().copied().max_by(f64::total_cmp).unwrap_or(*mid);
        (lo + *mid) / 2.0
    }
}

/// Percentile bootstrap confidence interval for the Hodges-Lehmann shift.
///
/// Each group is resampled with replacement `resamples` times. `level` is the confidence
/// level, for example `0.95`. The RNG is seeded, so the result is reproducible.
pub fn bootstrap_shift_ci(
    base: &[f64],
    head: &[f64],
    resamples: usize,
    level: f64,
    seed: u64,
) -> (f64, f64) {
    if base.is_empty() || head.is_empty() || resamples == 0 {
        return (f64::NAN, f64::NAN);
    }
    let mut rng = StdRng::seed_from_u64(seed);
    let mut est = Vec::with_capacity(resamples);
    let mut b = vec![0.0; base.len()];
    let mut h = vec![0.0; head.len()];
    let mut scratch = Vec::with_capacity(base.len() * head.len());
    for _ in 0..resamples {
        for s in b.iter_mut() {
            *s = base[rng.random_range(0..base.len())];
        }
        for s in h.iter_mut() {
            *s = head[rng.random_range(0..head.len())];
        }
        est.push(hodges_lehmann_with(&b, &h, &mut scratch));
    }
    est.sort_by(f64::total_cmp);
    let alpha = (1.0 - level) / 2.0;
    (
        quantile_sorted(&est, alpha),
        quantile_sorted(&est, 1.0 - alpha),
    )
}

/// Benjamini-Hochberg adjusted p-values (q-values), in the order of the input.
///
/// Rejecting every hypothesis with `q <= fdr` controls the false discovery rate at `fdr`
/// under independence or positive dependence.
pub fn benjamini_hochberg(p: &[f64]) -> Vec<f64> {
    let m = p.len();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&a, &b| p[a].total_cmp(&p[b]));
    let mut q = vec![0.0; m];
    let mut running = 1.0_f64;
    for (rank_from_end, &idx) in order.iter().enumerate().rev() {
        let adj = p[idx] * m as f64 / (rank_from_end + 1) as f64;
        running = running.min(adj);
        q[idx] = running.clamp(0.0, 1.0);
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn normal_cdf_reference_values() {
        // Standard normal table values.
        assert!(close(normal_cdf(0.0), 0.5, 1e-15));
        assert!(close(normal_cdf(1.0), 0.841_344_746_068_543, 1e-12));
        assert!(close(normal_cdf(1.96), 0.975_002_104_851_780, 1e-12));
        assert!(close(normal_cdf(-3.0), 0.001_349_898_031_630_1, 1e-12));
        assert!(close(normal_cdf(-6.0), 9.865_876_450_377e-10, 1e-18));
    }

    #[test]
    fn exact_p_matches_combinatorics() {
        // Fully separated 3 vs 3: 2 of C(6,3)=20 arrangements are as extreme.
        let r = mann_whitney(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]);
        assert_eq!(r.method, PValueMethod::Exact);
        assert!(close(r.p, 0.1, 1e-12));
        assert_eq!(r.u, 0.0);
        // Fully separated 5 vs 5: 2 / C(10,5) = 2 / 252.
        let r = mann_whitney(&[1., 2., 3., 4., 5.], &[6., 7., 8., 9., 10.]);
        assert!(close(r.p, 2.0 / 252.0, 1e-12));
    }

    #[test]
    fn exact_p_four_by_four() {
        // For n = m = 4 the U counts are 1,1,2,3,5,3,2,1,1 out of C(8,4) = 70 (Siegel and
        // Castellan, Table J). Observed U = 3 gives a one-sided 7/70 = 0.1, two-sided 0.2.
        let x = [1.1, 2.2, 3.3, 7.7];
        let y = [4.4, 5.5, 6.6, 8.8];
        let r = mann_whitney(&x, &y);
        assert_eq!(r.u, 3.0);
        assert!(close(r.p, 0.2, 1e-12));
    }

    #[test]
    fn identical_samples_give_p_one() {
        let r = mann_whitney(&[1.0; 6], &[1.0; 6]);
        assert!(close(r.p, 1.0, 1e-12));
        assert_eq!(r.method, PValueMethod::Permutation);
    }

    #[test]
    fn ties_use_permutation_for_small_samples() {
        let r = mann_whitney(&[0.0, 0.0, 0.0, 1.0], &[2.0, 2.0, 3.0, 3.0]);
        assert_eq!(r.method, PValueMethod::Permutation);
        assert!(r.p > 0.0 && r.p < 0.1);
    }

    #[test]
    fn large_samples_use_normal_approximation() {
        let x: Vec<f64> = (0..40).map(f64::from).collect();
        let y: Vec<f64> = (100..140).map(f64::from).collect();
        let r = mann_whitney(&x, &y);
        assert_eq!(r.method, PValueMethod::Normal);
        assert!(r.p < 1e-10);
    }

    #[test]
    fn empty_sample_is_not_significant() {
        assert_eq!(mann_whitney(&[], &[1.0]).p, 1.0);
    }

    #[test]
    fn hodges_lehmann_is_median_of_pairwise_differences() {
        assert_eq!(hodges_lehmann(&[1.0, 2.0, 3.0], &[2.0, 3.0, 4.0]), 1.0);
        assert!(hodges_lehmann(&[], &[1.0]).is_nan());
    }

    #[test]
    fn bootstrap_ci_is_reproducible_and_brackets_shift() {
        let base = [10.0, 10.2, 9.9, 10.1, 10.0, 9.8, 10.3, 10.1];
        let head: Vec<f64> = base.iter().map(|v| v + 2.0).collect();
        let a = bootstrap_shift_ci(&base, &head, 1000, 0.95, 7);
        let b = bootstrap_shift_ci(&base, &head, 1000, 0.95, 7);
        assert_eq!(a, b);
        assert!(a.0 > 1.5 && a.1 < 2.5, "{a:?}");
    }

    #[test]
    fn benjamini_hochberg_paper_example() {
        // Benjamini and Hochberg (1995), section 4 worked example: 15 hypotheses,
        // four are rejected at q = 0.05.
        let p = [
            0.0001, 0.0004, 0.0019, 0.0095, 0.0201, 0.0278, 0.0298, 0.0344, 0.0459, 0.3240, 0.4262,
            0.5719, 0.6528, 0.7590, 1.000,
        ];
        let q = benjamini_hochberg(&p);
        assert_eq!(q.iter().filter(|&&v| v <= 0.05).count(), 4);
        assert!(close(q[0], 0.0015, 1e-12));
        assert!(close(q[3], 0.035_625, 1e-9));
        assert!(close(q[14], 1.0, 1e-12));
    }

    #[test]
    fn benjamini_hochberg_keeps_input_order() {
        let q = benjamini_hochberg(&[0.5, 0.01, 0.2]);
        assert!(q[1] < q[2] && q[2] <= q[0]);
    }

    #[test]
    fn summary_helpers() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
        assert!(median(&[]).is_nan());
        assert_eq!(std_dev(&[1.0]), 0.0);
        assert!(close(
            std_dev(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]),
            2.138_089_935_299_395,
            1e-12
        ));
        assert_eq!(coefficient_of_variation(&[0.0, 0.0]), 0.0);
    }
}
