//! Keys, encryption and decryption.

use crate::field::{self, add, centred, from_signed, mul, sub, Ntt, Q64};
use crate::params::*;
use umbra_core::sampler::{CdtGaussian, ChaCha20Rng, RandomSource};

pub type Poly = [u32; N];

/// A ring ciphertext: masks, then the body. Its phase is
/// `body - sum(mask_u * s_u)`.
pub type RingCt = [Poly; POLYS];

pub fn zero_ct() -> Box<RingCt> {
    boxed([0; N])
}

/// A large array made on the heap, never on the stack.
pub(crate) fn boxed<T: Clone, const M: usize>(fill: T) -> Box<[T; M]> {
    match vec![fill; M].into_boxed_slice().try_into() {
        Ok(b) => b,
        Err(_) => unreachable!("the length is M"),
    }
}

/// The key holder's secret.
pub struct SecretKey {
    ring: [Poly; K],
    small: Vec<u32>,
}

/// What a bidder encrypts with: `(A, A*s + e)`, a Module-LWE public key.
#[derive(Clone)]
pub struct PublicKey {
    a: Vec<[Poly; K]>,
    b: Vec<Poly>,
}

/// What a worker computes with. It cannot decrypt anything.
///
/// Both keys are kept in the order their hash trees use. `crate::gate` makes
/// its own faster copy.
#[derive(Clone)]
pub struct EvalKey {
    /// `[step][k][row][poly]`, evaluated at `psi^(2k+1)`. A row is `(u, j)`
    /// with `row = u * L + j`.
    pub bsk: Vec<u32>,
    /// `[m][chunk][tau][j]`: output place, then input coefficient
    /// `chunk = u * COLS + rho`, `i = rho + COLS * tau`, then digit.
    pub ksk: Vec<u32>,
}

/// Numbers for one CMUX step at one point, and for one output of one
/// key-switching chunk. Each is one leaf.
pub const BSK_LEAF: usize = ROWS * POLYS;
pub const KSK_LEAF: usize = RADIX * KS_L;

/// Key-switching chunks: one for each column of each mask.
pub const CHUNKS: usize = K * COLS;

impl EvalKey {
    pub fn bsk_leaf(&self, step: usize, k: usize) -> &[u32] {
        let at = (step * N + k) * BSK_LEAF;
        &self.bsk[at..at + BSK_LEAF]
    }

    pub fn ksk_leaf(&self, m: usize, chunk: usize) -> &[u32] {
        let at = (m * CHUNKS + chunk) * KSK_LEAF;
        &self.ksk[at..at + KSK_LEAF]
    }
}

/// Randomness for keys and encryption: ChaCha20 and an integer-only discrete
/// Gaussian, both from `umbra_core::sampler`.
pub struct Randomness {
    source: ChaCha20Rng,
    ring: CdtGaussian,
    small: CdtGaussian,
}

impl Randomness {
    /// `seed` must come from the operating system, or from a browser's
    /// `crypto.getRandomValues`. A fixed one is for tests only.
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let table = |sigma| CdtGaussian::new(sigma).expect("the set's widths are valid");
        Randomness {
            source: ChaCha20Rng::from_key(seed, 0),
            ring: table(SIGMA_RING),
            small: table(SIGMA_SMALL),
        }
    }

    pub fn from_os() -> Result<Self, umbra_core::SamplerError> {
        let mut seed = [0; 32];
        umbra_core::sampler::os_random_bytes(&mut seed)?;
        Ok(Self::from_seed(seed))
    }

    fn uniform(&mut self) -> u32 {
        self.source.next_below(Q64) as u32
    }

    fn uniform_poly(&mut self) -> Poly {
        std::array::from_fn(|_| self.uniform())
    }

    fn ternary_poly(&mut self) -> Poly {
        std::array::from_fn(|_| from_signed(self.source.next_below(3) as i64 - 1))
    }

    fn error_poly(&mut self) -> Poly {
        std::array::from_fn(|_| from_signed(self.ring.sample(&mut self.source)))
    }
}

fn transform(ntt: &Ntt, p: &Poly) -> Poly {
    let mut a = boxed::<[u32; 1], N>([0]);
    for i in 0..N {
        a[i][0] = p[i];
    }
    ntt.forward(&mut a);
    std::array::from_fn(|k| a[ntt.place[k] as usize][0])
}

fn untransform(ntt: &Ntt, p: &Poly) -> Poly {
    let mut a = boxed::<[u32; 1], N>([0]);
    for k in 0..N {
        a[ntt.place[k] as usize][0] = p[k];
    }
    ntt.inverse(&mut a);
    std::array::from_fn(|i| a[i][0])
}

/// `sum(x_i * y_i)`, all evaluated.
fn dot(x: &[Poly], y: &[Poly]) -> Poly {
    std::array::from_fn(|k| {
        x.iter()
            .zip(y)
            .fold(0, |acc, (x, y)| add(acc, mul(x[k], y[k])))
    })
}

fn plus(x: &Poly, y: &Poly) -> Poly {
    std::array::from_fn(|i| add(x[i], y[i]))
}

impl SecretKey {
    pub fn generate(rng: &mut Randomness) -> Self {
        SecretKey {
            ring: std::array::from_fn(|_| rng.ternary_poly()),
            small: (0..SMALL_N)
                .map(|_| rng.source.next_below(2) as u32)
                .collect(),
        }
    }

    pub fn public_key(&self, rng: &mut Randomness) -> PublicKey {
        let ntt = Ntt::new();
        let s = self.ring.each_ref().map(|p| transform(&ntt, p));
        let a: Vec<[Poly; K]> = (0..K)
            .map(|_| std::array::from_fn(|_| rng.uniform_poly()))
            .collect();
        let b = a
            .iter()
            .map(|row| plus(&dot(row, &s), &transform(&ntt, &rng.error_poly())))
            .collect();
        PublicKey { a, b }
    }

    pub fn eval_key(&self, rng: &mut Randomness) -> EvalKey {
        EvalKey {
            bsk: self.bootstrapping_key(rng),
            ksk: self.switching_key(rng),
        }
    }

    fn bootstrapping_key(&self, rng: &mut Randomness) -> Vec<u32> {
        let ntt = Ntt::new();
        let s = self.ring.each_ref().map(|p| transform(&ntt, p));
        let mut out = vec![0; SMALL_N * N * BSK_LEAF];
        for (step, &z) in self.small.iter().enumerate() {
            for row in 0..ROWS {
                let mask: [Poly; K] = std::array::from_fn(|_| rng.uniform_poly());
                let body = plus(&dot(&mask, &s), &transform(&ntt, &rng.error_poly()));
                let (u, j) = (row / L, row % L);
                let message = mul(z, 1 << (BG_DROP + BG_BITS * j as u32));
                for k in 0..N {
                    let at = (step * N + k) * BSK_LEAF + row * POLYS;
                    for v in 0..K {
                        out[at + v] = mask[v][k];
                    }
                    out[at + K] = body[k];
                    // A constant is the same number at every point.
                    out[at + u] = add(out[at + u], message);
                }
            }
        }
        out
    }

    fn switching_key(&self, rng: &mut Randomness) -> Vec<u32> {
        let mut out = vec![0; (SMALL_N + 1) * CHUNKS * KSK_LEAF];
        for chunk in 0..CHUNKS {
            for tau in 0..RADIX {
                let coefficient = self.ring[chunk / COLS][chunk % COLS + COLS * tau];
                for j in 0..KS_L {
                    let place = |m: usize| (m * CHUNKS + chunk) * KSK_LEAF + tau * KS_L + j;
                    let message = mul(coefficient, 1 << (KS_DROP + KS_BITS * j as u32));
                    let error = from_signed(rng.small.sample(&mut rng.source));
                    let mut body = add(message, error);
                    for m in 0..SMALL_N {
                        let a = rng.uniform();
                        out[place(m)] = a;
                        body = add(body, mul(a, self.small[m]));
                    }
                    out[place(SMALL_N)] = body;
                }
            }
        }
        out
    }

    /// The phase of coefficient `k`: the message plus its error.
    fn phase(&self, ct: &RingCt, k: usize) -> u32 {
        let mut phase = ct[K][k];
        for u in 0..K {
            for i in 0..N {
                phase = sub(phase, mul(extracted(&ct[u], k, i), self.ring[u][i]));
            }
        }
        phase
    }

    pub fn decrypt(&self, ct: &RingCt, k: usize) -> bool {
        centred(self.phase(ct, k)) > 0
    }

    /// How far the phase is from the bit's exact value, as a share of what
    /// would flip it.
    pub fn noise(&self, ct: &RingCt, k: usize) -> f64 {
        let off = centred(self.phase(ct, k)).unsigned_abs() as i64 - MU as i64;
        off.abs() as f64 / MU as f64
    }

    /// How far a gate's rotations are from where its bit puts them, in steps
    /// of `X`. A gate gives a wrong bit if this reaches `N / 4`.
    pub fn drift(&self, rotations: &[u32]) -> i64 {
        let turns = self.small.iter().zip(rotations);
        let phase = turns.fold(rotations[SMALL_N] as i64, |sum, (&s, &a)| {
            sum - (s * a) as i64
        });
        // A gate's sum is odd, so the exact values are N/4, 3N/4 and so on.
        let half = N as i64 / 4;
        (phase.rem_euclid(2 * half)) - half
    }
}

impl PublicKey {
    /// Encrypts up to `N` bits, one to a coefficient. Unused coefficients hold
    /// zero, which is neither true nor false.
    pub fn encrypt(&self, bits: &[bool], rng: &mut Randomness) -> Box<RingCt> {
        assert!(bits.len() <= N, "a ciphertext holds {N} bits");
        let ntt = Ntt::new();
        let r: [Poly; K] = std::array::from_fn(|_| transform(&ntt, &rng.ternary_poly()));
        let mut ct = zero_ct();
        for u in 0..K {
            let column: Vec<Poly> = self.a.iter().map(|row| row[u]).collect();
            ct[u] = plus(&untransform(&ntt, &dot(&column, &r)), &rng.error_poly());
        }
        ct[K] = plus(&untransform(&ntt, &dot(&self.b, &r)), &rng.error_poly());
        for (c, &bit) in ct[K].iter_mut().zip(bits) {
            *c = if bit { add(*c, MU) } else { sub(*c, MU) };
        }
        ct
    }
}

/// Coefficient `i` of the LWE mask that reads coefficient `k` of a ring
/// ciphertext with mask polynomial `mask`.
pub fn extracted(mask: &Poly, k: usize, i: usize) -> u32 {
    if i <= k {
        mask[k - i]
    } else {
        field::neg(mask[N + k - i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encryption_round_trips_at_every_coefficient() {
        let mut rng = Randomness::from_seed([3; 32]);
        let sk = SecretKey::generate(&mut rng);
        let pk = sk.public_key(&mut rng);
        let bits: Vec<bool> = (0..N).map(|i| i * i % 7 < 3).collect();
        let ct = pk.encrypt(&bits, &mut rng);
        for k in 0..N {
            assert_eq!(sk.decrypt(&ct, k), bits[k]);
            assert!(sk.noise(&ct, k) < 1e-4);
        }
    }
}
