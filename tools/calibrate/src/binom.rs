//! Exact binomial confidence intervals (Clopper-Pearson) without special functions.

/// `ln(k!)` for `k` in `0..=n`.
fn ln_factorials(n: usize) -> Vec<f64> {
    let mut t = Vec::with_capacity(n + 1);
    t.push(0.0);
    for i in 1..=n {
        t.push(t[i - 1] + (i as f64).ln());
    }
    t
}

/// `P(X <= k)` for `X ~ Binomial(n, p)`, summed from the log pmf.
fn cdf(lf: &[f64], n: usize, k: usize, p: f64) -> f64 {
    if p <= 0.0 {
        return 1.0;
    }
    if p >= 1.0 {
        return if k >= n { 1.0 } else { 0.0 };
    }
    let (lp, lq) = (p.ln(), (1.0 - p).ln());
    let mut sum = 0.0;
    for i in 0..=k.min(n) {
        let ln_pmf = lf[n] - lf[i] - lf[n - i] + i as f64 * lp + (n - i) as f64 * lq;
        sum += ln_pmf.exp();
    }
    sum.min(1.0)
}

/// Finds `p` in `[0, 1]` where the decreasing function `f` crosses `target`.
fn bisect_decreasing(f: impl Fn(f64) -> f64, target: f64) -> f64 {
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        if f(mid) > target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Two-sided Clopper-Pearson interval for `k` successes in `n` trials at the given
/// confidence level (for example 0.95). Returns `(0, 1)` for `n == 0`.
pub fn clopper_pearson(k: usize, n: usize, confidence: f64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let k = k.min(n);
    let alpha = 1.0 - confidence;
    let lf = ln_factorials(n);
    // Lower bound: P(X >= k | p) = alpha/2, i.e. 1 - cdf(k-1) = alpha/2.
    let lower = if k == 0 {
        0.0
    } else {
        // 1 - cdf(k-1, p) increases with p, so use cdf(k-1, p) which decreases.
        bisect_decreasing(|p| cdf(&lf, n, k - 1, p), 1.0 - alpha / 2.0)
    };
    // Upper bound: P(X <= k | p) = alpha/2; cdf decreases with p.
    let upper = if k == n {
        1.0
    } else {
        bisect_decreasing(|p| cdf(&lf, n, k, p), alpha / 2.0)
    };
    (lower, upper)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-4, "{a} vs {b}");
    }

    #[test]
    fn matches_published_values() {
        // Reference values of the exact (beta quantile) interval, 95 percent.
        let (lo, hi) = clopper_pearson(1, 10, 0.95);
        close(lo, 0.002_529);
        close(hi, 0.445_017);
        let (lo, hi) = clopper_pearson(5, 10, 0.95);
        close(lo, 0.187_086);
        close(hi, 0.812_914);
    }

    #[test]
    fn zero_successes_has_closed_form_upper_bound() {
        let (lo, hi) = clopper_pearson(0, 10, 0.95);
        assert_eq!(lo, 0.0);
        close(hi, 1.0 - 0.025_f64.powf(0.1));
        // Rule of three: about 3/n for large n.
        let (_, hi) = clopper_pearson(0, 300, 0.95);
        assert!((hi - 3.689 / 300.0).abs() < 1e-4, "{hi}");
    }

    #[test]
    fn all_successes_mirror_zero() {
        let (lo, hi) = clopper_pearson(10, 10, 0.95);
        assert_eq!(hi, 1.0);
        close(lo, 0.025_f64.powf(0.1));
    }

    #[test]
    fn empty_sample_is_uninformative() {
        assert_eq!(clopper_pearson(0, 0, 0.95), (0.0, 1.0));
    }

    #[test]
    fn interval_contains_the_estimate_and_narrows_with_n() {
        let (lo1, hi1) = clopper_pearson(3, 30, 0.95);
        let (lo2, hi2) = clopper_pearson(30, 300, 0.95);
        assert!(lo1 <= 0.1 && 0.1 <= hi1);
        assert!(lo2 <= 0.1 && 0.1 <= hi2);
        assert!(hi2 - lo2 < hi1 - lo1);
    }
}
