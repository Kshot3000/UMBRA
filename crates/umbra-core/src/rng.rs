//! Deterministic, std-only PRNG and samplers.
//!
//! WARNING: this is a *teaching* PRNG. SplitMix64 seeding + xoshiro256++ is
//! fast and statistically decent, but it is NOT a CSPRNG. Anyone who observes
//! enough output can reconstruct the state and predict the stream, which
//! would be fatal for real keys. Production UMBRA must plug in an OS CSPRNG
//! behind the same sampler interfaces (see the crypto-agility traits in
//! `params.rs`). Determinism here is a feature for tests and reproducible
//! benchmarks, not for deployment.

/// SplitMix64: turns a single 64-bit seed into a well-mixed stream / seed
/// material for xoshiro256++.
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// xoshiro256++ generator (Blackman & Vigna). Period 2^256 - 1.
#[derive(Clone, Debug)]
pub struct Rng {
    s: [u64; 4],
    /// Spare Gaussian from Box-Muller (it produces two at a time).
    spare_gaussian: Option<f64>,
}

fn rotl(x: u64, k: u32) -> u64 {
    (x << k) | (x >> (64 - k))
}

impl Rng {
    pub fn from_seed(seed: u64) -> Self {
        let mut sm = SplitMix64::new(seed);
        Self {
            s: [sm.next_u64(), sm.next_u64(), sm.next_u64(), sm.next_u64()],
            spare_gaussian: None,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let result = rotl(self.s[0].wrapping_add(self.s[3]), 23).wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = rotl(self.s[3], 45);
        result
    }

    /// Uniform in [0, n). Uses rejection sampling to avoid modulo bias for
    /// small n; for the field modulus we also use this (n = q < 2^31, so
    /// rejection is rare and the bias argument stays simple and honest).
    pub fn next_below(&mut self, n: u64) -> u64 {
        assert!(n > 0);
        // Largest multiple of n that fits in 2^64 is not representable when
        // n is a power of two; masking approach for that case:
        if n.is_power_of_two() {
            return self.next_u64() & (n - 1);
        }
        let zone = u64::MAX - u64::MAX % n;
        loop {
            let v = self.next_u64();
            if v < zone {
                return v % n;
            }
        }
    }

    /// Uniform f64 in (0, 1] (never 0, so `ln` in Box-Muller is safe).
    fn next_open01(&mut self) -> f64 {
        // 53 random bits -> [0,1), then map to (0,1].
        let v = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        1.0 - v
    }

    /// One sample from N(0, sigma^2), via Box-Muller.
    ///
    /// Box-Muller is convenient and exact enough for a reference build, but
    /// it is *not* constant-time and its floating-point tails are a known
    /// side-channel / correctness concern in production lattice crypto.
    /// A production sampler should use a CDT (cumulative distribution
    /// table) or Knuth-Yao sampler with fixed precision. See
    /// docs/ARCHITECTURE_CRITIQUE.md.
    pub fn gaussian(&mut self, sigma: f64) -> i64 {
        // Sigma is the error distribution's only parameter, and every
        // caller's params struct carries it in a public field, so this
        // sampler is the choke point where it must be judged. The
        // failure modes are silent: a NaN sigma makes every sample
        // `NaN.round() as i64` = 0 and a zero sigma does the same by
        // definition — either way encryption runs with NO error term,
        // which voids the LWE assumption without any error surfacing;
        // an infinite sigma saturates every sample to i64 extremes;
        // a negative sigma silently samples with |sigma|. Reject all
        // of them here, release-active, before the spare is consumed
        // (the spare path multiplies by this call's sigma too).
        assert!(
            sigma.is_finite() && sigma > 0.0,
            "gaussian sigma must be finite and positive, got {sigma}"
        );
        if let Some(z) = self.spare_gaussian.take() {
            return (z * sigma).round() as i64;
        }
        let u1 = self.next_open01();
        let u2 = self.next_open01();
        let r = (-2.0 * u1.ln()).sqrt();
        let theta = 2.0 * std::f64::consts::PI * u2;
        let z0 = r * theta.cos();
        let z1 = r * theta.sin();
        self.spare_gaussian = Some(z1);
        (z0 * sigma).round() as i64
    }

    /// Ternary sample in {-1, 0, 1} with (roughly) equal probability.
    /// Used for the RLWE secret: small secrets keep the noise term `a*s`
    /// cheap to reason about and are standard in TFHE-style schemes.
    pub fn ternary(&mut self) -> i64 {
        match self.next_below(3) {
            0 => -1,
            1 => 0,
            _ => 1,
        }
    }

    /// Uniform sample in [0, q).
    pub fn uniform_mod(&mut self, q: u64) -> u64 {
        self.next_below(q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_stream() {
        let mut a = Rng::from_seed(42);
        let mut b = Rng::from_seed(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn gaussian_mean_and_spread_are_sane() {
        let mut rng = Rng::from_seed(7);
        let n = 20_000;
        let mut sum = 0i64;
        let mut sumsq = 0i64;
        for _ in 0..n {
            let v = rng.gaussian(3.2);
            sum += v;
            sumsq += v * v;
        }
        let mean = sum as f64 / n as f64;
        let var = sumsq as f64 / n as f64 - mean * mean;
        assert!(mean.abs() < 0.15, "mean {mean}");
        assert!((var.sqrt() - 3.2).abs() < 0.25, "std {}", var.sqrt());
    }

    #[test]
    #[should_panic(expected = "sigma must be finite and positive")]
    fn gaussian_rejects_nan_sigma() {
        // Previously silent: every sample was `NaN.round() as i64` = 0,
        // i.e. encryption with no error term at all.
        let mut rng = Rng::from_seed(3);
        let _ = rng.gaussian(f64::NAN);
    }

    #[test]
    #[should_panic(expected = "sigma must be finite and positive")]
    fn gaussian_rejects_zero_sigma() {
        // Previously silent: a zero sigma is a noiseless scheme by
        // definition — the LWE assumption is void and nothing complained.
        let mut rng = Rng::from_seed(3);
        let _ = rng.gaussian(0.0);
    }

    #[test]
    #[should_panic(expected = "sigma must be finite and positive")]
    fn gaussian_rejects_negative_sigma() {
        // Previously silent: samples came out with |sigma|, so a sign
        // error in a parameter table was indistinguishable from intent.
        let mut rng = Rng::from_seed(3);
        let _ = rng.gaussian(-3.2);
    }

    #[test]
    #[should_panic(expected = "sigma must be finite and positive")]
    fn gaussian_rejects_infinite_sigma() {
        // Previously silent garbage: every sample saturated to an i64
        // extreme, burying the plaintext under maximal noise.
        let mut rng = Rng::from_seed(3);
        let _ = rng.gaussian(f64::INFINITY);
    }

    #[test]
    fn ternary_stays_in_range() {
        let mut rng = Rng::from_seed(1);
        for _ in 0..1000 {
            assert!((-1..=1).contains(&rng.ternary()));
        }
    }
}
