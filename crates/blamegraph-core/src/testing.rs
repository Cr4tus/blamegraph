//! Helpers that generate synthetic runs. Used by this workspace's tests and benchmarks;
//! not part of the stable API.

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use crate::folded::Folded;
use crate::model::RunData;

/// Returns a seeded RNG.
pub fn rng(seed: u64) -> StdRng {
    StdRng::seed_from_u64(seed)
}

/// Standard normal sample (Box-Muller).
pub fn normal(rng: &mut StdRng) -> f64 {
    let u1: f64 = 1.0 - rng.random::<f64>();
    let u2: f64 = rng.random::<f64>();
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

/// Log-normal factor with mean 1 and the given coefficient of variation.
pub fn noise_factor(rng: &mut StdRng, cv: f64) -> f64 {
    if cv <= 0.0 {
        return 1.0;
    }
    let sigma2 = (1.0 + cv * cv).ln();
    (sigma2.sqrt() * normal(rng) - sigma2 / 2.0).exp()
}

/// One synthetic CPU profile.
///
/// `stacks` lists `(folded stack, seconds)`. Every stack gets independent noise of
/// `cv`, and the whole run gets a shared "machine drift" factor of `drift_cv`, as on a
/// shared CI runner. Wall time is the sum of all stacks.
pub fn synthetic_run(
    rng: &mut StdRng,
    stacks: &[(&str, f64)],
    hz: f64,
    cv: f64,
    drift_cv: f64,
) -> RunData {
    let drift = noise_factor(rng, drift_cv);
    let mut folded = Folded::new();
    let mut wall = 0.0;
    for (stack, secs) in stacks {
        let s = secs * drift * noise_factor(rng, cv);
        wall += s;
        let samples = (s * hz).round() as u64;
        if samples > 0 {
            folded.add(stack, samples);
        }
    }
    RunData {
        wall_secs: wall,
        sample_hz: hz,
        cpu: Some(folded),
        ..RunData::default()
    }
}
