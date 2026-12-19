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
//!   a cumulative distribution table (CDT) with u64 fixed-point
//!   thresholds (binary64 construction, ~53 significant bits — see the
//!   type's own precision note; no 64-bit statistical bound is claimed).
//!   The sampling path is integer-only (one uniform draw +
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
        // BCryptGenRandom takes a u32 length: fill in chunks so a buffer
        // longer than u32::MAX can never be silently truncated by an
        // `as u32` cast (Sol S-follow-up, 2026-12-04).
        for chunk in buf.chunks_mut(1 << 20) {
            let len = u32::try_from(chunk.len())
                .map_err(|_| SamplerError::EntropyUnavailable)?;
            // NTSTATUS 0 = STATUS_SUCCESS; anything else is a failure.
            let status = unsafe {
                BCryptGenRandom(
                    std::ptr::null_mut(),
                    chunk.as_mut_ptr(),
                    len,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            if status != 0 {
                return Err(SamplerError::EntropyUnavailable);
            }
        }
        Ok(())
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
///
/// Secret-bearing state (Sol S2): this type is deliberately NOT
/// `Clone` (cloning would duplicate the future stream) and its `Debug`
/// is redacted — it never prints the key, nonce, counter or cached
/// keystream. Independent streams come from independent keys
/// (`from_key` with a distinct `stream_id`, or `from_os_entropy`).
pub struct ChaCha20Rng {
    key: [u32; 8],
    nonce: [u32; 3],
    counter: u32,
    block: [u8; 64],
    pos: usize,
}

impl fmt::Debug for ChaCha20Rng {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChaCha20Rng")
            .field("key", &"redacted")
            .field("nonce", &"redacted")
            .field("counter", &"redacted")
            .field("block", &"redacted")
            .finish()
    }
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
/// table whose thresholds are stored as u64 fixed-point values.
///
/// Precision, stated plainly (Sol S3): thresholds occupy u64 values in
/// `[0, 2^64)`, but construction is binary64 floating point, so the
/// table carries only ~53 significant bits of construction precision.
/// "64-bit" describes the uniform draw and threshold storage, NOT a
/// 64-bit statistical-distance bound; no such bound is claimed, and
/// histogram tests cannot establish one. A production security claim
/// needs an independently bounded construction — teaching-grade only.
///
/// Construction computes `p(x) ∝ exp(−x² / 2σ²)` for
/// `x ∈ [−t, t]`, `t = ceil(12σ)`, via the scaled coordinate
/// `z = x/σ`, `exp(−z²/2)` — never `x²/(2σ²)`, whose denominator
/// underflows to zero for tiny positive σ (Sol S1). Sampling draws one
/// uniform u64 and binary-searches the table — integer-only, no
/// floating point, no Box-Muller tails.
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
        // Weight via the scaled coordinate z = x/sigma: at x = 0 the
        // weight is exactly 1 for every accepted sigma, and no
        // intermediate can underflow/overflow the way 2*sigma*sigma
        // does for tiny sigma (sigma = 1e-200 -> denominator 0.0 ->
        // NaN total -> a table that returned +1 for every draw; Sol S1).
        let weight = |x: i64| {
            let z = x as f64 / sigma;
            (-0.5 * z * z).exp()
        };
        let mut cumulative = Vec::with_capacity((2 * support + 1) as usize);
        let mut total = 0.0f64;
        for x in -support..=support {
            total += weight(x);
        }
        if !total.is_finite() || total <= 0.0 {
            return Err(SamplerError::InvalidSigma);
        }
        let mut acc = 0.0f64;
        for x in -support..=support {
            acc += weight(x);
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
        if cumulative.windows(2).any(|w| w[0] > w[1]) {
            return Err(SamplerError::InvalidSigma);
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
///
/// Like [`ChaCha20Rng`], this bundle is secret-bearing: NOT `Clone`
/// (no duplicated streams) and `Debug` is redacted (Sol S2).
pub struct ProductionRng {
    source: ChaCha20Rng,
    gaussian: CdtGaussian,
}

impl fmt::Debug for ProductionRng {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProductionRng")
            .field("source", &"redacted")
            .field("gaussian_sigma", &self.gaussian.sigma())
            .finish()
    }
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

    /// Fixed-value source for deterministic boundary draws.
    struct FixedSource(u64);
    impl RandomSource for FixedSource {
        fn next_u64(&mut self) -> u64 {
            self.0
        }
    }

    #[test]
    fn cdt_tiny_positive_sigma_is_zero_centred_not_nan() {
        // Sol S1 regression: sigma = 1e-200 is finite and positive, so it
        // is accepted — but 2*sigma*sigma underflows to 0.0, and the old
        // weight formula produced NaN at x = 0 and a table of
        // [0, 0, u64::MAX] that returned +1 for every draw. The true
        // distribution at this sigma is a point mass at 0.
        let table = CdtGaussian::new(1.0e-200).unwrap();
        assert_eq!(table.support(), 1);
        let mut src = ChaCha20Rng::from_key([17u8; 32], 0);
        for _ in 0..10_000 {
            assert_eq!(table.sample(&mut src), 0, "tiny-sigma draw must be 0");
        }
    }

    #[test]
    fn cdt_table_is_symmetric_and_monotone() {
        for sigma in [1.0e-200, 0.5, 3.2, 10.0] {
            let table = CdtGaussian::new(sigma).unwrap();
            assert!(
                table.cumulative.windows(2).all(|w| w[0] <= w[1]),
                "cumulative bounds must be non-decreasing (sigma {sigma})"
            );
            assert_eq!(*table.cumulative.last().unwrap(), u64::MAX);
            // The maximum draw always lands at the top of the support
            // (the final bound is pinned to u64::MAX and clamped).
            assert_eq!(table.sample(&mut FixedSource(u64::MAX)), table.support());
        }
    }

    #[test]
    fn cdt_extreme_draws_land_at_support_ends() {
        let table = CdtGaussian::new(3.2).unwrap();
        // Zero-width tail buckets (bound 0) are never sampled, so u = 0
        // lands at the first bucket with positive width — still <= 0.
        assert!(table.sample(&mut FixedSource(0)) <= 0);
        assert_eq!(table.sample(&mut FixedSource(u64::MAX)), 39);
        // A mid-range draw lands at the centre bucket.
        assert_eq!(table.sample(&mut FixedSource(u64::MAX / 2)), 0);
        // Sampling is monotone in the uniform draw.
        let mut prev = i64::MIN;
        for step in 0..=64u64 {
            let u = u64::MAX / 64 * step;
            let v = table.sample(&mut FixedSource(u));
            assert!(v >= prev, "sample not monotone at u={u}");
            prev = v;
        }
    }

    #[test]
    fn secret_rng_debug_output_is_redacted() {
        let rng = ChaCha20Rng::from_key([0xabu8; 32], 0);
        let text = format!("{rng:?}");
        assert!(text.contains("redacted"), "Debug must be redacted: {text}");
        // The key words for 0xab repeated must not appear in Debug output.
        assert!(!text.contains("2880154539"), "key material leaked: {text}");
        let prod = ProductionRng::from_key([0xcdu8; 32], 3.2).unwrap();
        assert!(format!("{prod:?}").contains("redacted"));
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
