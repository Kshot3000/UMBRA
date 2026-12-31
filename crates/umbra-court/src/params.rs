//! The parameter set, fixed at compile time.
//!
//! One set, `COURT_V1`. Everything a contract has to know about the scheme is
//! in this file, and `contracts/cardano/lib/umbra_court/params.ak` repeats it.

/// The modulus: a 30-bit prime with `2^23 | Q - 1`. The same one as
/// `umbra_core::RlweParams::Q`.
pub const Q: u32 = 998_244_353;

/// Ring degree. Polynomials live in `Z_Q[X] / (X^N + 1)`.
pub const N: usize = 512;

/// Mask polynomials in a ring ciphertext, so the ring secret has `K * N`
/// coefficients.
pub const K: usize = 3;

/// Polynomials in a ring ciphertext: `K` masks and one body.
pub const POLYS: usize = K + 1;

/// Dimension of the small LWE secret, and so the CMUX steps in a bootstrap.
pub const SMALL_N: usize = 800;

/// Dimension of the LWE secret read off a ring secret.
pub const BIG_N: usize = K * N;

/// Bootstrapping gadget: `L` balanced digits of `BG_BITS` bits. The lowest
/// `BG_DROP` bits are rounded away.
pub const L: usize = 2;
pub const BG_BITS: u32 = 10;
pub const BG_DROP: u32 = 30 - BG_BITS * L as u32;

/// Rows of one bootstrapping-key element: `POLYS * L`.
pub const ROWS: usize = POLYS * L;

/// Key-switching gadget, the same way.
pub const KS_L: usize = 3;
pub const KS_BITS: u32 = 5;
pub const KS_DROP: u32 = 30 - KS_BITS * KS_L as u32;

/// Error widths: ring ciphertexts, and the key-switching key.
pub const SIGMA_RING: f64 = 3.2;
pub const SIGMA_SMALL: f64 = 16384.0;

/// A bit is `+MU` (true) or `-MU` (false).
pub const MU: u32 = Q / 8;

/// A transform is checked in two passes, over `COLS` columns of `RADIX`
/// numbers and then `RADIX` rows of `COLS` numbers.
pub const RADIX: usize = 32;
pub const COLS: usize = N / RADIX;

/// The trace keeps the accumulator after every `STRIDE` CMUX steps.
pub const STRIDE: usize = 8;
pub const SEGMENTS: usize = SMALL_N / STRIDE;

/// Depth of a gate's subtree, and how many gates a job can have.
pub const SEGMENT_DEPTH: usize = 7;
pub const GATE_DEPTH: usize = 8;
pub const MAX_GATES: usize = 1 << GATE_DEPTH;

/// Ciphertexts a gate can read.
pub const MAX_REFS: usize = 4;

/// Depth of the tree of input ciphertexts.
pub const INPUT_DEPTH: usize = 4;

const _: () = {
    assert!(SEGMENTS < 1 << SEGMENT_DEPTH);
    assert!(RADIX * COLS == N);
    assert!(SMALL_N < 1024);
};
