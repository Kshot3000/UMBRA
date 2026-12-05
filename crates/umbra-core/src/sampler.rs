//! Production samplers — U5 step 4 (CSPRNG + CDT discrete Gaussian).
//!
//! This module is the production counterpart of the teaching sampler in
//! `rng.rs`. It provides:
//!
//! - [`ChaCha20Rng`] — a ChaCha20 stream CSPRNG (RFC 8439 block function,
//!   IETF layout: 32-bit block counter, 96-bit nonce), seeded either from
//!   an explicit 32-byte key (tests, reproducible benches) or from OS
//!   entropy via [`ChaCha20Rng::from_os_entropy`].
//! - [`os_random_bytes`] — the OS entropy source: `/dev/urandom` on Unix,
//!   `BCryptGenRandom` (system-preferred RNG) on Windows. No external
//!   crates; the crate stays std-only.
//! - [`CdtGaussian`] — a discrete Gaussian sampler over the integers using
//!   a cumulative distribution table (CDT) at 64-bit fixed-point
//!   precision. The sampling path is integer-only (one uniform draw +
//!   binary search); floating point is used once, at table construction,
//!   so the Box-Muller float-tail and timing concerns recorded in
//!   `docs/ARCHITECTURE_CRITIQUE.md` do not apply to sampling.
//! - [`ProductionRng`] — the bundle an encrypt path consumes: a CSPRNG
//!   source plus a CDT table for one sigma, exposing the same method
//!   surface as the teaching [`crate::Rng`] (`next_u64`, `next_below`,
//!   `ternary`, `uniform_mod`, `gaussian`).
//!
//! HONEST STATUS: the sampler is implemented and gated by the tests in
//! this module, but the encrypt paths still take `&mut Rng` (the teaching
//! PRNG) — wiring `ProductionRng` into them is a type-level substitution
//! (identical method surface by design) that lands after the open
//! defect-queue branches merge, so their alien gates stay on stable
//! heads. Nothing in this module, by itself, upgrades any parameter set
//! or any security claim: the sets stay teaching-grade until the
//! estimator programme (U5 step 3 / E1) says otherwise. The CDT table is
//! also not constant-time (binary search over a public table leaks the
//! sample's magnitude range through timing, as with most CDT samplers);
//! that is a recorded limit, not a hidden one.

use std::fmt;

/// A source of uniform 64-bit words. Implemented by the teaching
/// [`crate::Rng`] (deterministic, NOT a CSPRNG) and by [`ChaCha20Rng`]
/// (the production source).
pub trait RandomSource {
    fn next_u64(&mut self) -> u64;

    /// Fill `out` with random bytes, little-endian word order.
    fn fill_bytes(&mut self, out: &mut [u8]) {
        for chunk in out.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }

    /// Uniform in [0, n): rejection sampling, no modulo bias (same
    /// construction as `Rng::next_below`).
    fn next_below(&mut self, n: u64) -> u64 {
        assert!(n > 0);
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
}

impl RandomSource for crate::rng::Rng {
    fn next_u64(&mut self) -> u64 {
        crate::rng::Rng::next_u64(self)
    }
}

/// Errors a production sampler can refuse with. Sampler construction
/// never panics on bad parameters — it returns one of these, in line
/// with the defect-class rule that unvalidated inputs are rejected with
/// a typed error at the foundation, not a panic or a silent clamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SamplerError {
    /// Sigma was zero, negative, NaN, or infinite.
    InvalidSigma,
    /// Sigma so large the CDT support would exceed the table bound.
    SigmaTooLarge,
    /// The OS entropy source was unavailable or short.
    EntropyUnavailable,
}

impl fmt::Display for SamplerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SamplerError::InvalidSigma => write!(f, "sigma must be finite and > 0"),
            SamplerError::SigmaTooLarge => {
                write!(f, "sigma too large for the CDT table bound")
            }
            SamplerError::EntropyUnavailable => {
                write!(f, "OS entropy source unavailable or short read")
            }
        }
    }
}

impl std::error::Error for SamplerError {}

/// Read `buf.len()` bytes from the operating system's CSPRNG.
///
/// - Unix: `/dev/urandom`, read to fill (short reads looped).
/// - Windows: `BCryptGenRandom` with `BCRYPT_USE_SYSTEM_PREFERRED_RNG`,
///   the documented no-handle system RNG entry point.
/// - Anything else: [`SamplerError::EntropyUnavailable`].
pub fn os_random_bytes(buf: &mut [u8]) -> Result<(), SamplerError> {
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut file =
            std::fs::File::open("/dev/urandom").map_err(|_| SamplerError::EntropyUnavailable)?;
        file.read_exact(buf)
            .map_err(|_| SamplerError::EntropyUnavailable)?;
        Ok(())
    }
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(
                alg_handle: *mut core::ffi::c_void,
                buffer: *mut u8,
                buffer_len: u32,
                flags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        // NTSTATUS 0 = STATUS_SUCCESS; anything else is a failure.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(SamplerError::EntropyUnavailable)
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = buf;
        Err(SamplerError::EntropyUnavailable)
    }
}

/// ChaCha quarter-round (RFC 8439 §2.1).
fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

/// One ChaCha20 block (RFC 8439 §2.3): 64 bytes of keystream for the
/// given key / counter / nonce state words.
fn chacha20_block(key: &[u32; 8], counter: u32, nonce: &[u32; 3]) -> [u8; 64] {
    let mut state = [
        0x6170_7865,
        0x3320_646e,
        0x7962_2d32,
        0x6b20_6574, // "expand 32-byte k"
        key[0],
        key[1],
        key[2],
        key[3],
        key[4],
        key[5],
        key[6],
        key[7],
        counter,
        nonce[0],
        nonce[1],
        nonce[2],
    ];
    let mut work = state;
    for _ in 0..10 {
        // Column rounds, then diagonal rounds.
        quarter_round(&mut work, 0, 4, 8, 12);
        quarter_round(&mut work, 1, 5, 9, 13);
        quarter_round(&mut work, 2, 6, 10, 14);
        quarter_round(&mut work, 3, 7, 11, 15);
        quarter_round(&mut work, 0, 5, 10, 15);
        quarter_round(&mut work, 1, 6, 11, 12);
        quarter_round(&mut work, 2, 7, 8, 13);
        quarter_round(&mut work, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        let word = work[i].wrapping_add(state[i]);
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// ChaCha20 stream CSPRNG. The 96-bit nonce is `[0, 0, stream_id]`; the
/// 32-bit block counter increments per block and, on wrap, increments
/// the middle nonce word — a key/nonce pair never repeats a block.
#[derive(Clone, Debug)]
pub struct ChaCha20Rng {
    key: [u32; 8],
    nonce: [u32; 3],
    counter: u32,
    block: [u8; 64],
    pos: usize,
}

impl ChaCha20Rng {
    /// Deterministic stream from an explicit key — for tests and
    /// reproducible benchmarks ONLY. Production keying material comes
    /// from [`ChaCha20Rng::from_os_entropy`].
    pub fn from_key(key: [u8; 32], stream_id: u32) -> Self {
        let mut words = [0u32; 8];
        for i in 0..8 {
            words[i] = u32::from_le_bytes(key[4 * i..4 * i + 4].try_into().unwrap());
        }
        Self {
            key: words,
            nonce: [0, 0, stream_id],
            counter: 0,
            block: [0u8; 64],
            pos: 64, // force block generation on first draw
        }
    }

    /// Production constructor: 32 bytes of OS entropy as the key.
    pub fn from_os_entropy() -> Result<Self, SamplerError> {
        let mut key = [0u8; 32];
        os_random_bytes(&mut key)?;
        Ok(Self::from_key(key, 0))
    }

    fn refill(&mut self) {
        self.block = chacha20_block(&self.key, self.counter, &self.nonce);
        self.pos = 0;
        self.counter = self.counter.wrapping_add(1);
        if self.counter == 0 {
            // Counter wrapped: move to a fresh nonce lane so no
            // (key, nonce, counter) triple is ever reused.
            self.nonce[1] = self.nonce[1].wrapping_add(1);
        }
    }
}

impl RandomSource for ChaCha20Rng {
    fn next_u64(&mut self) -> u64 {
        if self.pos + 8 > 64 {
            self.refill();
        }
        let word = u64::from_le_bytes(self.block[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        word
    }

    fn fill_bytes(&mut self, out: &mut [u8]) {
        // Byte-wise drain: the byte stream is by construction identical
        // to the little-endian byte order of the next_u64 stream.
        for byte in out.iter_mut() {
            if self.pos >= 64 {
                self.refill();
            }
            *byte = self.block[self.pos];
            self.pos += 1;
        }
    }
}

/// Tail cut for the CDT, in sigmas. The mass beyond 12 sigma of a
/// discrete Gaussian is below 2^-64 relative weight for the sigmas this
/// crate uses, i.e. below the table's own fixed-point resolution; the
/// bound is part of the sampler's stated distribution, not an
/// approximation hidden from callers (see `support()`).
pub const CDT_TAIL_SIGMAS: f64 = 12.0;

/// Largest support half-width the table will build (bounds memory and
/// construction time; far above any sigma this crate's sets carry).
pub const CDT_MAX_SUPPORT: i64 = 1 << 20;

/// Discrete Gaussian over the integers via a cumulative distribution
/// table at 2^64 fixed-point precision.
///
/// Construction computes `p(x) ∝ exp(−x² / 2σ²)` for
/// `x ∈ [−t, t]`, `t = ceil(12σ)`, and stores the cumulative sums scaled
/// to `[0, 2^64)`. Sampling draws one uniform u64 and binary-searches
/// the table — integer-only, no floating point, no Box-Muller tails.
#[derive(Clone, Debug)]
pub struct CdtGaussian {
    sigma: f64,
    /// Support is `[-support, +support]`.
    support: i64,
    /// Cumulative upper bounds, length `2*support + 1`, non-decreasing,
    /// last entry exactly `u64::MAX`.
    cumulative: Vec<u64>,
}

impl CdtGaussian {
    pub fn new(sigma: f64) -> Result<Self, SamplerError> {
        if !sigma.is_finite() || sigma <= 0.0 {
            return Err(SamplerError::InvalidSigma);
        }
        let support = (sigma * CDT_TAIL_SIGMAS).ceil() as i64;
        if support > CDT_MAX_SUPPORT {
            return Err(SamplerError::SigmaTooLarge);
        }
        let mut cumulative = Vec::with_capacity((2 * support + 1) as usize);
        let mut total = 0.0f64;
        for x in -support..=support {
            let xf = x as f64;
            total += (-xf * xf / (2.0 * sigma * sigma)).exp();
        }
        let mut acc = 0.0f64;
        for x in -support..=support {
            let xf = x as f64;
            acc += (-xf * xf / (2.0 * sigma * sigma)).exp();
            // Scale the running mass fraction to [0, 2^64). The final
            // entry is pinned to u64::MAX below so every draw lands.
            let scaled = (acc / total) * 18446744073709551616.0; // 2^64
            let bound = if scaled >= 18446744073709551616.0 {
                u64::MAX
            } else {
                scaled as u64
            };
            cumulative.push(bound);
        }
        if let Some(last) = cumulative.last_mut() {
            *last = u64::MAX;
        }
        Ok(Self {
            sigma,
            support,
            cumulative,
        })
    }

    pub fn sigma(&self) -> f64 {
        self.sigma
    }

    /// Half-width of the sampled support: every sample lies in
    /// `[-support(), +support()]`.
    pub fn support(&self) -> i64 {
        self.support
    }

    /// Draw one sample. Integer-only path: one uniform word from
    /// `source` plus a binary search over the cumulative table.
    pub fn sample<S: RandomSource>(&self, source: &mut S) -> i64 {
        let u = source.next_u64();
        let idx = self.cumulative.partition_point(|&bound| bound <= u);
        // idx is in [0, 2*support] because the last bound is u64::MAX > u
        // unless u == u64::MAX, in which case partition_point returns
        // the full length and we clamp to the top of the support.
        let idx = idx.min(self.cumulative.len() - 1);
        idx as i64 - self.support
    }
}

/// Production random source + sampler bundle: a [`ChaCha20Rng`] and a
/// [`CdtGaussian`] for one sigma, exposing the same method surface as
/// the teaching [`crate::Rng`] so encrypt paths can adopt it by type
/// substitution.
#[derive(Clone, Debug)]
pub struct ProductionRng {
    source: ChaCha20Rng,
    gaussian: CdtGaussian,
}

impl ProductionRng {
    /// Build from an explicit key (tests / reproducible benches only).
    pub fn from_key(key: [u8; 32], sigma: f64) -> Result<Self, SamplerError> {
        Ok(Self {
            source: ChaCha20Rng::from_key(key, 0),
            gaussian: CdtGaussian::new(sigma)?,
        })
    }

    /// Production constructor: OS-entropy key, CDT table for `sigma`.
    pub fn from_os_entropy(sigma: f64) -> Result<Self, SamplerError> {
        Ok(Self {
            source: ChaCha20Rng::from_os_entropy()?,
            gaussian: CdtGaussian::new(sigma)?,
        })
    }

    pub fn next_u64(&mut self) -> u64 {
        self.source.next_u64()
    }

    pub fn next_below(&mut self, n: u64) -> u64 {
        self.source.next_below(n)
    }

    /// One discrete-Gaussian sample from the CDT table.
    pub fn gaussian(&mut self) -> i64 {
        self.gaussian.sample(&mut self.source)
    }

    /// Ternary sample in {-1, 0, 1}, uniform — same contract as
    /// `Rng::ternary`.
    pub fn ternary(&mut self) -> i64 {
        match self.next_below(3) {
            0 => -1,
            1 => 0,
            _ => 1,
        }
    }

    /// Uniform sample in [0, q) — same contract as `Rng::uniform_mod`.
    pub fn uniform_mod(&mut self, q: u64) -> u64 {
        self.next_below(q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_bytes(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn chacha20_block_matches_rfc8439_appendix_a1_vector1() {
        // RFC 8439 Appendix A.1, test vector #1: all-zero key, nonce and
        // counter in the IETF layout used here.
        let block = chacha20_block(&[0u32; 8], 0, &[0u32; 3]);
        let expected = hex_bytes(
            "76b8e0ada0f13d90405d6ae55386bd28bdd219b8\
             a08ded1aa836efcc8b770dc7da41597c5157488d\
             7724e03fb8d84a376a43b8f41518a11cc387b669\
             b2ee6586",
        );
        assert_eq!(&block[..], &expected[..]);
    }

    #[test]
    fn chacha_stream_is_deterministic_and_key_sensitive() {
        let mut a = ChaCha20Rng::from_key([7u8; 32], 0);
        let mut b = ChaCha20Rng::from_key([7u8; 32], 0);
        let mut c = ChaCha20Rng::from_key([8u8; 32], 0);
        let mut differ = false;
        for _ in 0..1000 {
            let (x, y, z) = (a.next_u64(), b.next_u64(), c.next_u64());
            assert_eq!(x, y);
            differ |= x != z;
        }
        assert!(differ, "different keys must produce different streams");
    }

    #[test]
    fn chacha_fill_bytes_matches_next_u64_stream() {
        let mut a = ChaCha20Rng::from_key([3u8; 32], 0);
        let mut b = ChaCha20Rng::from_key([3u8; 32], 0);
        let mut bytes = [0u8; 200];
        a.fill_bytes(&mut bytes);
        for chunk in bytes.chunks_exact(8) {
            let word = u64::from_le_bytes(chunk.try_into().unwrap());
            assert_eq!(word, b.next_u64());
        }
    }

    #[test]
    fn os_entropy_source_delivers_distinct_nonzero_buffers() {
        let mut x = [0u8; 32];
        let mut y = [0u8; 32];
        match (os_random_bytes(&mut x), os_random_bytes(&mut y)) {
            (Ok(()), Ok(())) => {
                assert!(x.iter().any(|&b| b != 0), "entropy buffer all zero");
                assert_ne!(x, y, "two OS entropy draws must differ");
            }
            // A platform without a wired source must refuse loudly, and
            // from_os_entropy must surface the same refusal.
            _ => {
                assert!(matches!(
                    ChaCha20Rng::from_os_entropy(),
                    Err(SamplerError::EntropyUnavailable)
                ));
            }
        }
    }

    #[test]
    fn cdt_rejects_invalid_sigma() {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                CdtGaussian::new(bad).unwrap_err(),
                SamplerError::InvalidSigma,
                "sigma {bad}"
            );
        }
        assert_eq!(
            CdtGaussian::new(1.0e9).unwrap_err(),
            SamplerError::SigmaTooLarge
        );
    }

    #[test]
    fn cdt_samples_stay_inside_support() {
        let table = CdtGaussian::new(3.2).unwrap();
        assert_eq!(table.support(), 39); // ceil(12 * 3.2)
        let mut src = ChaCha20Rng::from_key([9u8; 32], 0);
        for _ in 0..50_000 {
            let v = table.sample(&mut src);
            assert!((-39..=39).contains(&v), "sample {v} outside support");
        }
    }

    #[test]
    fn cdt_distribution_matches_the_discrete_gaussian() {
        // Independent in-test recomputation of the target probabilities
        // from the defining formula, compared bucket-by-bucket against
        // observed frequencies with a generous (6+ sigma) tolerance.
        let sigma = 3.2f64;
        let table = CdtGaussian::new(sigma).unwrap();
        let mut src = ChaCha20Rng::from_key([11u8; 32], 0);
        let n = 200_000usize;
        let mut counts = std::collections::HashMap::new();
        let mut sum = 0i64;
        let mut sumsq = 0i64;
        for _ in 0..n {
            let v = table.sample(&mut src);
            *counts.entry(v).or_insert(0usize) += 1;
            sum += v;
            sumsq += v * v;
        }
        let total: f64 = (-39..=39)
            .map(|x| (-((x as f64) * (x as f64)) / (2.0 * sigma * sigma)).exp())
            .sum();
        for x in -6i64..=6 {
            let p = (-((x as f64) * (x as f64)) / (2.0 * sigma * sigma)).exp() / total;
            let observed = *counts.get(&x).unwrap_or(&0) as f64 / n as f64;
            let tol = 6.0 * (p * (1.0 - p) / n as f64).sqrt() + 1e-4;
            assert!(
                (observed - p).abs() < tol,
                "P({x}): expected {p:.5}, observed {observed:.5}, tol {tol:.5}"
            );
        }
        let mean = sum as f64 / n as f64;
        let var = sumsq as f64 / n as f64 - mean * mean;
        assert!(mean.abs() < 0.05, "mean {mean}");
        assert!((var.sqrt() - sigma).abs() < 0.06, "std {}", var.sqrt());
    }

    #[test]
    fn cdt_distribution_at_a_second_sigma() {
        let table = CdtGaussian::new(10.0).unwrap();
        let mut src = ChaCha20Rng::from_key([13u8; 32], 0);
        let n = 100_000usize;
        let mut sum = 0i64;
        let mut sumsq = 0i64;
        for _ in 0..n {
            let v = table.sample(&mut src);
            sum += v;
            sumsq += v * v;
        }
        let mean = sum as f64 / n as f64;
        let var = sumsq as f64 / n as f64 - mean * mean;
        assert!(mean.abs() < 0.15, "mean {mean}");
        assert!((var.sqrt() - 10.0).abs() < 0.2, "std {}", var.sqrt());
    }

    #[test]
    fn production_rng_surface_matches_teaching_contracts() {
        let mut rng = ProductionRng::from_key([5u8; 32], 3.2).unwrap();
        for _ in 0..1000 {
            assert!((-1..=1).contains(&rng.ternary()));
            assert!(rng.uniform_mod(998_244_353) < 998_244_353);
            assert!(rng.next_below(7) < 7);
        }
        // Gaussian draws respect the CDT support for sigma = 3.2.
        for _ in 0..10_000 {
            assert!((-39..=39).contains(&rng.gaussian()));
        }
    }
}
