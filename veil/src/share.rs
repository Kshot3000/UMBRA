//! Splitting secret numbers into two lists that each look random.

use ff::FromUniformBytes;
use rand::{CryptoRng, RngCore, SeedableRng};
use rand_chacha::ChaCha20Rng;

use crate::Fq;

/// Which list of public points a commitment uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Basis {
    Monomial,
    Lagrange,
}

/// What one helper is sent for one commitment.
#[derive(Clone, Debug)]
pub enum Share {
    /// The random half, as the 32 bytes it is expanded from.
    Seed([u8; 32]),
    /// The secret minus the random half.
    Masked(Vec<Fq>),
}

impl Share {
    /// The numbers this share stands for.
    pub fn expand(&self, n: usize) -> Vec<Fq> {
        match self {
            Share::Seed(seed) => expand(seed, n),
            Share::Masked(v) => v.clone(),
        }
    }

    /// Bytes the share takes on the wire, without framing.
    pub fn wire_len(&self) -> usize {
        match self {
            Share::Seed(_) => 32,
            Share::Masked(v) => 32 * v.len(),
        }
    }
}

/// `n` field elements from a seed. 64 bytes of ChaCha20 per element, so the
/// reduction's bias is below 2^-256.
pub fn expand(seed: &[u8; 32], n: usize) -> Vec<Fq> {
    let mut rng = ChaCha20Rng::from_seed(*seed);
    let mut wide = [0u8; 64];
    (0..n)
        .map(|_| {
            rng.fill_bytes(&mut wide);
            Fq::from_uniform_bytes(&wide)
        })
        .collect()
}

/// A seed never used before.
pub fn fresh_seed(rng: &mut (impl RngCore + CryptoRng)) -> [u8; 32] {
    let mut seed = [0u8; 32];
    rng.fill_bytes(&mut seed);
    seed
}

/// `secret − expand(seed)`.
pub fn mask(secret: &[Fq], seed: &[u8; 32]) -> Vec<Fq> {
    let mut out = expand(seed, secret.len());
    for (o, s) in out.iter_mut().zip(secret) {
        *o = *s - *o;
    }
    out
}

#[cfg(test)]
mod tests {
    use ff::{Field, PrimeField};
    use rand::rngs::OsRng;

    use super::*;

    #[test]
    fn halves_add_up_to_the_secret() {
        let secret: Vec<Fq> = (0..100).map(|_| Fq::random(OsRng)).collect();
        let seed = fresh_seed(&mut OsRng);
        let sum: Vec<Fq> = mask(&secret, &seed)
            .iter()
            .zip(expand(&seed, 100))
            .map(|(a, b)| *a + b)
            .collect();
        assert_eq!(sum, secret);
    }

    /// Real columns are mostly zeros, repeats and tiny numbers. None of that
    /// may survive masking.
    #[test]
    fn a_masked_column_of_zeros_shows_no_structure() {
        let n = 8192;
        let masked = mask(&vec![Fq::ZERO; n], &fresh_seed(&mut OsRng));
        let distinct: std::collections::HashSet<_> = masked.iter().map(|x| x.to_repr()).collect();
        assert_eq!(distinct.len(), n);
        // Mean of bit 0 over 8192 fair coins: 6 standard deviations is 272.
        let odd = masked.iter().filter(|x| bool::from(x.is_odd())).count() as i64;
        assert!((odd - 4096).abs() < 272, "{odd} odd values of 8192");
    }

    #[test]
    fn the_same_secret_is_never_sent_twice_the_same_way() {
        let secret = vec![Fq::ONE; 16];
        let a = mask(&secret, &fresh_seed(&mut OsRng));
        let b = mask(&secret, &fresh_seed(&mut OsRng));
        assert!(a.iter().zip(&b).all(|(x, y)| x != y));
    }
}
