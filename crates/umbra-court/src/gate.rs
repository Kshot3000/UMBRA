//! One gate: add up to four encrypted bits, take the sign, and come out with a
//! fresh ciphertext.
//!
//! This is gate bootstrapping as in TFHE (Chillotti, Gama, Georgieva and
//! Izabachène), with a prime modulus and an exact number-theoretic transform
//! where TFHE uses a floating-point one. That is slower per operation and it is
//! the point: two honest machines, whatever their hardware, end with the same
//! bytes, so a disagreement always means that one of them is wrong.

use crate::field::{add, centred, from_signed, mul, neg, reduce_sum, sub, to_mont, Ntt, Q64};
use crate::params::*;
use crate::scheme::{boxed, extracted, zero_ct, EvalKey, RingCt, CHUNKS, KSK_LEAF};

/// Where a gate reads a bit from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Coefficient `bit` of input ciphertext `ct`.
    Input { ct: usize, bit: usize },
    /// The result of an earlier gate.
    Gate(usize),
}

/// `sign(constant * MU + sum(weight * source))`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    pub constant: i8,
    pub refs: Vec<(i8, Source)>,
}

/// A gate's sources, looked up.
pub struct Operands<'a> {
    pub constant: i8,
    pub refs: Vec<(i8, &'a RingCt, usize)>,
}

impl Operands<'_> {
    /// Coefficient `i` of mask `u` of the sum.
    pub fn mask(&self, u: usize, i: usize) -> u32 {
        self.refs.iter().fold(0, |acc, &(w, ct, k)| {
            add(acc, mul(from_signed(w as i64), extracted(&ct[u], k, i)))
        })
    }

    pub fn body(&self) -> u32 {
        let start = mul(from_signed(self.constant as i64), MU);
        self.refs.iter().fold(start, |acc, &(w, ct, k)| {
            add(acc, mul(from_signed(w as i64), ct[K][k]))
        })
    }
}

/// Balanced digit `j` of `x`, lowest first: `x` is close to
/// `sum(digit_j * 2^(drop + bits * j))`.
///
/// `x` is taken as the residue nearest zero, so the top digit never carries.
#[inline(always)]
pub fn digit(x: u32, j: usize, bits: u32, drop: u32, count: usize) -> i32 {
    let half = 1 << (bits - 1);
    let mut offset = 0;
    let mut i = 0;
    while i < count {
        offset |= half << (bits * i as u32);
        i += 1;
    }
    let shifted = ((centred(x) + (1 << (drop - 1))) >> drop) + offset;
    ((shifted >> (bits * j as u32)) & ((1 << bits) - 1)) - half
}

pub fn ring_digit(x: u32, j: usize) -> i32 {
    digit(x, j, BG_BITS, BG_DROP, L)
}

pub fn switch_digit(x: u32, j: usize) -> i32 {
    digit(x, j, KS_BITS, KS_DROP, KS_L)
}

/// `round(x * 2N / Q) mod 2N`.
pub fn to_rotation(x: u32) -> u32 {
    let two_n = 2 * N as u64;
    ((x as u64 * two_n + Q64 / 2) / Q64 % two_n) as u32
}

/// `SMALL_N + 1` rotations: what drives the CMUX steps, then the starting one.
pub type Rotations = Vec<u32>;

/// The accumulator before the first step: `MU * (1 + X + ...)` turned back by
/// `start`.
pub fn first_accumulator(start: u32) -> Box<RingCt> {
    let mut acc = zero_ct();
    for i in 0..N {
        acc[K][i] = if (i + start as usize) % (2 * N) < N {
            MU
        } else {
            neg(MU)
        };
    }
    acc
}

type Lanes<const W: usize> = [[u32; W]; N];

/// The evaluation key laid out for speed, with the transform's tables.
pub struct Evaluator {
    ntt: Ntt,
    /// `[step][place][poly]` with a lane for each row, times `2^32`.
    bsk: Vec<[[u32; ROWS]; POLYS]>,
    /// `[chunk][tau][j]` rows of `SMALL_N + 1` numbers.
    ksk: Vec<u32>,
}

impl Evaluator {
    pub fn new(key: &EvalKey) -> Self {
        let ntt = Ntt::new();
        let mut bsk = vec![[[0; ROWS]; POLYS]; SMALL_N * N];
        for step in 0..SMALL_N {
            for k in 0..N {
                let from = key.bsk_leaf(step, k);
                let to = &mut bsk[step * N + ntt.place[k] as usize];
                for row in 0..ROWS {
                    for v in 0..POLYS {
                        to[v][row] = to_mont(from[row * POLYS + v]);
                    }
                }
            }
        }
        let width = SMALL_N + 1;
        let mut ksk = vec![0; key.ksk.len()];
        for m in 0..width {
            for chunk in 0..CHUNKS {
                for (t, &x) in key.ksk_leaf(m, chunk).iter().enumerate() {
                    ksk[(chunk * KSK_LEAF + t) * width + m] = x;
                }
            }
        }
        Evaluator { ntt, bsk, ksk }
    }

    /// Switches the gate's sum to the small secret and rounds it.
    pub fn rotations(&self, gate: &Operands) -> Rotations {
        let width = SMALL_N + 1;
        let mut sums = vec![0i64; width];
        for chunk in 0..CHUNKS {
            for tau in 0..RADIX {
                let x = gate.mask(chunk / COLS, chunk % COLS + COLS * tau);
                for j in 0..KS_L {
                    let d = switch_digit(x, j) as i64;
                    let at = ((chunk * KSK_LEAF) + tau * KS_L + j) * width;
                    for (sum, &key) in sums.iter_mut().zip(&self.ksk[at..at + width]) {
                        // At most 4,608 terms below 2^34 each.
                        *sum -= d * key as i64;
                    }
                }
            }
        }
        sums[SMALL_N] += gate.body() as i64;
        sums.iter().map(|&s| to_rotation(from_signed(s))).collect()
    }

    /// Runs the CMUX steps of segment `segment` (from 0) on `acc`.
    pub fn segment(&self, acc: &mut RingCt, rotations: &[u32], segment: usize) {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has AVX2, which is all the function needs.
            return unsafe { self.segment_avx2(acc, rotations, segment) };
        }
        self.segment_any(acc, rotations, segment)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn segment_avx2(&self, acc: &mut RingCt, rotations: &[u32], segment: usize) {
        self.segment_any(acc, rotations, segment)
    }

    #[inline(always)]
    fn segment_any(&self, acc: &mut RingCt, rotations: &[u32], segment: usize) {
        let mut digits = boxed::<[u32; ROWS], N>([0; ROWS]);
        let mut out = boxed::<[u32; POLYS], N>([0; POLYS]);
        for step in segment * STRIDE..(segment + 1) * STRIDE {
            self.cmux(acc, rotations[step], step, &mut digits, &mut out);
        }
    }

    /// `acc += key[step] x ((X^turn - 1) * acc)`.
    #[inline(always)]
    fn cmux(
        &self,
        acc: &mut RingCt,
        turn: u32,
        step: usize,
        digits: &mut Lanes<ROWS>,
        out: &mut Lanes<POLYS>,
    ) {
        if turn == 0 {
            return;
        }
        for u in 0..POLYS {
            for i in 0..N {
                let d = turned_minus(&acc[u], turn, i);
                for j in 0..L {
                    let x = ring_digit(d, j);
                    digits[i][u * L + j] = (x + ((x >> 31) & Q as i32)) as u32;
                }
            }
        }
        self.ntt.forward(digits);
        let key = &self.bsk[step * N..(step + 1) * N];
        for ((d, key), out) in digits.iter().zip(key).zip(out.iter_mut()) {
            for v in 0..POLYS {
                let mut sum = 0u64;
                for row in 0..ROWS {
                    sum += d[row] as u64 * key[v][row] as u64;
                }
                out[v] = reduce_sum(sum);
            }
        }
        self.ntt.inverse(out);
        for v in 0..POLYS {
            for i in 0..N {
                acc[v][i] = add(acc[v][i], out[i][v]);
            }
        }
    }

    /// The whole gate, without a trace.
    pub fn run(&self, gate: &Operands) -> Box<RingCt> {
        let rotations = self.rotations(gate);
        let mut acc = first_accumulator(rotations[SMALL_N]);
        for s in 0..SEGMENTS {
            self.segment(&mut acc, &rotations, s);
        }
        acc
    }
}

/// Coefficient `i` of `(X^turn - 1) * p`.
#[inline(always)]
pub fn turned_minus(p: &[u32; N], turn: u32, i: usize) -> u32 {
    let from = (i + 2 * N - turn as usize) % (2 * N);
    let x = if from < N { p[from] } else { neg(p[from - N]) };
    sub(x, p[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheme::{Randomness, SecretKey};

    #[test]
    fn digits_rebuild_the_number() {
        for x in (0..Q).step_by(9_999_991).chain([Q - 1, Q / 2, Q / 2 + 1]) {
            for (bits, drop, count) in [(BG_BITS, BG_DROP, L), (KS_BITS, KS_DROP, KS_L)] {
                let mut sum = 0i64;
                for j in 0..count {
                    let d = digit(x, j, bits, drop, count);
                    assert!((-(1 << (bits - 1))..1 << (bits - 1)).contains(&d));
                    sum += (d as i64) << (drop + bits * j as u32);
                }
                assert!((sum - centred(x) as i64).abs() <= 1 << (drop - 1));
            }
        }
    }

    #[test]
    fn gates_compute_and_leave_room() {
        let mut rng = Randomness::from_seed([4; 32]);
        let sk = SecretKey::generate(&mut rng);
        let pk = sk.public_key(&mut rng);
        let eval = Evaluator::new(&sk.eval_key(&mut rng));
        let cts: Vec<_> = [[false, false], [false, true], [true, false], [true, true]]
            .iter()
            .map(|bits| pk.encrypt(bits, &mut rng))
            .collect();
        for (n, ct) in cts.iter().enumerate() {
            let (a, b) = (n & 2 != 0, n & 1 != 0);
            for (constant, wa, wb, want) in
                [(-1, 1, 1, a && b), (1, 1, 1, a || b), (-1, -1, 1, !a && b)]
            {
                let gate = Operands {
                    constant,
                    refs: vec![(wa, ct, 0), (wb, ct, 1)],
                };
                let started = std::time::Instant::now();
                let out = eval.run(&gate);
                println!("{:?} noise {}", started.elapsed(), sk.noise(&out, 0));
                assert_eq!(sk.decrypt(&out, 0), want);
                assert!(sk.noise(&out, 0) < 0.1);
            }
        }
    }
}
