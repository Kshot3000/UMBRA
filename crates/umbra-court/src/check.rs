//! The one step a contract runs.
//!
//! A dispute ends with one number of the worker's that a challenger says is
//! wrong. That number is a short sum over a few leaves of the same tree, so the
//! challenger opens those leaves and the contract works the number out. If it
//! comes to anything else, the worker is caught. An honest worker's numbers all
//! come out right, so nobody can win against one.
//!
//! This is the reference for `contracts/cardano/lib/umbra_court/check.ak` and
//! follows it line by line. It shares no code with the fast path in `gate.rs`
//! beyond arithmetic modulo `Q`.

use crate::circuit::GATE_BYTES;
use crate::field::{add, centred, from_signed, inv, mul, neg, pow, psi, sub};
use crate::gate::to_rotation;
use crate::merkle::{self, fold, Hash};
use crate::params::*;
use crate::scheme::{BSK_LEAF, CHUNKS, KSK_LEAF};
use crate::trace::*;

/// What a job is, as the contract knows it: five roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roots {
    pub circuit: Hash,
    pub inputs: Hash,
    pub bsk: Hash,
    pub ksk: Hash,
    /// The worker's claim.
    pub trace: Hash,
}

/// Bytes with the way to a root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    pub data: Vec<u8>,
    pub path: Vec<Hash>,
}

/// Why a contract would refuse a proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// An opening does not lead to the root it should.
    Opening,
    /// The number is right.
    NothingWrong,
    /// The proof is for another kind of number.
    Shape,
}

pub type Checked<T> = Result<T, Refusal>;

impl Opening {
    fn check(&self, bytes: usize, index: usize, depth: usize, root: Hash) -> Checked<&[u8]> {
        if self.data.len() != bytes {
            return Err(Refusal::Shape);
        }
        match fold(merkle::leaf(&self.data), index, &self.path, depth) {
            Some(r) if r == root => Ok(&self.data),
            _ => Err(Refusal::Opening),
        }
    }
}

fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[4 * at..4 * at + 4].try_into().expect("four bytes"))
}

/// `x` as a residue. A worker can write any 32 bits, and what it wrote counts
/// as its value modulo `Q`.
fn residue(x: u32) -> u32 {
    x % Q
}

fn column_index(u: usize, column: usize) -> usize {
    u * COLS + column
}

/// `psi^e` for any `e`, also a negative one.
fn root_of_unity(e: i64) -> u32 {
    pow(psi(), e.rem_euclid(2 * N as i64) as u64)
}

/// `sum(terms[n] * x^n)`.
fn horner(terms: impl DoubleEndedIterator<Item = u32>, x: u32) -> u32 {
    terms.rev().fold(0, |acc, t| add(mul(acc, x), t))
}

/// Where the accumulator before a step comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// The first step of a gate: from the starting rotation.
    Start(Opening),
    /// The first step of a later segment: leaves in the trace.
    Trace(Vec<Opening>),
    /// A later step of a segment: leaves of a page the worker showed.
    Page(Vec<Opening>),
}

/// Shows that a word of a segment page is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    Half { rotation: Opening, before: Before },
    Product { halves: Vec<Opening>, key: Opening },
    HalfBack { product: Opening },
    Accumulator { back: Opening, before: Before },
}

/// A word of a page, as the contract's record places it.
#[derive(Clone, Copy, Debug)]
pub struct Spot<'a> {
    pub gate: usize,
    /// From 1: the accumulator after this segment.
    pub segment: usize,
    /// All the segment's page roots.
    pub pages: &'a [Hash],
    pub page: usize,
}

impl Spot<'_> {
    fn step_in_segment(&self) -> usize {
        self.page / PAGES
    }

    fn step(&self) -> usize {
        (self.segment - 1) * STRIDE + self.step_in_segment()
    }

    fn page_of_step(&self, number: usize) -> Hash {
        self.pages[self.step_in_segment() * PAGES + number]
    }

    /// Columns of polynomial `u` of the accumulator before this step.
    fn before(
        &self,
        roots: &Roots,
        before: &Before,
        u: usize,
        wanted: &[usize],
    ) -> Checked<Vec<[u32; RADIX]>> {
        let open = |openings: &[Opening], depth: usize, first: usize, root: Hash| {
            if openings.len() != wanted.len() {
                return Err(Refusal::Shape);
            }
            let columns = openings.iter().zip(wanted).map(|(o, &c)| {
                let data = o.check(4 * RADIX, first + c, depth, root)?;
                Ok(std::array::from_fn(|t| residue(word(data, t))))
            });
            columns.collect()
        };
        match before {
            Before::Page(openings) if self.step_in_segment() > 0 => {
                let root = self.pages[self.page / PAGES * PAGES - POLYS + u];
                open(openings, 4, 0, root)
            }
            Before::Trace(openings) if self.step_in_segment() == 0 && self.segment > 1 => {
                let first = ((self.gate << SEGMENT_DEPTH) + self.segment - 1) * POLYS * COLS;
                open(openings, 21, first + column_index(u, 0), roots.trace)
            }
            Before::Start(start) if self.step() == 0 => {
                let start = rotation(roots, self.gate, start, SMALL_N)? as usize;
                let column = |&c: &usize| {
                    std::array::from_fn(|t| match (u, (c + COLS * t + start) % (2 * N) < N) {
                        (K, true) => MU,
                        (K, false) => neg(MU),
                        _ => 0,
                    })
                };
                Ok(wanted.iter().map(column).collect())
            }
            _ => Err(Refusal::Shape),
        }
    }
}

/// Rotation `m` of a gate, from the trace.
fn rotation(roots: &Roots, gate: usize, opening: &Opening, m: usize) -> Checked<u32> {
    let per_leaf = ROTATION_LEAF / 2;
    let index = (gate << (SEGMENT_DEPTH + 4)) + m / per_leaf;
    let data = opening.check(ROTATION_LEAF, index, 19, roots.trace)?;
    let at = m % per_leaf * 2;
    let value = u16::from_le_bytes([data[at], data[at + 1]]);
    Ok(value as u32 % (2 * N as u32))
}

/// A balanced digit, written as a contract writes it.
fn digit(x: u32, j: usize, bits: u32, drop: u32, count: u32) -> u32 {
    let half = 1i64 << (bits - 1);
    let offset: i64 = (0..count).map(|i| half << (bits * i)).sum();
    let shifted = ((centred(x) as i64 + (1 << (drop - 1))) >> drop) + offset;
    from_signed((shifted >> (bits * j as u32)) % (1 << bits) - half)
}

/// The value that word `at` of the page should have.
pub fn expected(roots: &Roots, spot: &Spot, at: usize, proof: &Proof) -> Checked<u32> {
    match (Page::of(spot.page % PAGES), proof) {
        (
            Page::Half(row),
            Proof::Half {
                rotation: turn,
                before,
            },
        ) => {
            let (u, j) = (row / L, row % L);
            let (r, c) = (at / COLS, at % COLS);
            let turn = rotation(roots, spot.gate, turn, spot.step())? as usize;
            let from = (c + 2 * N - turn) % COLS;
            let columns = spot.before(roots, before, u, &[c, from])?;
            let terms = (0..RADIX).map(|t| {
                let source = (c + COLS * t + 2 * N - turn) % (2 * N);
                let x = columns[1][source % N / COLS];
                let turned = if source < N { x } else { neg(x) };
                digit(sub(turned, columns[0][t]), j, BG_BITS, BG_DROP, L as u32)
            });
            Ok(horner(terms, root_of_unity((COLS * (2 * r + 1)) as i64)))
        }
        (Page::Product(v), Proof::Product { halves, key }) => {
            let (r, s) = (at / COLS, at % COLS);
            let k = r + RADIX * s;
            let point = root_of_unity(2 * k as i64 + 1);
            let key = key.check(4 * BSK_LEAF, spot.step() * N + k, BSK_DEPTH, roots.bsk)?;
            if halves.len() != ROWS {
                return Err(Refusal::Shape);
            }
            let mut sum = 0;
            for (row, half) in halves.iter().enumerate() {
                let data = half.check(4 * COLS, r, 5, spot.page_of_step(row))?;
                let value = horner((0..COLS).map(|c| residue(word(data, c))), point);
                sum = add(sum, mul(value, word(key, row * POLYS + v)));
            }
            Ok(sum)
        }
        (Page::HalfBack(v), Proof::HalfBack { product }) => {
            let (c, r) = (at / RADIX, at % RADIX);
            let data = product.check(4 * COLS, r, 5, spot.page_of_step(ROWS + v))?;
            let sum = horner(
                (0..COLS).map(|s| residue(word(data, s))),
                root_of_unity(-((2 * RADIX * c) as i64)),
            );
            Ok(mul(sum, root_of_unity(-(((2 * r + 1) * c) as i64))))
        }
        (Page::Accumulator(v), Proof::Accumulator { back, before }) => {
            let (c, t) = (at / RADIX, at % RADIX);
            let data = back.check(4 * RADIX, c, 4, spot.page_of_step(ROWS + POLYS + v))?;
            let old = spot.before(roots, before, v, &[c])?[0][t];
            let sum = horner(
                (0..RADIX).map(|r| residue(word(data, r))),
                root_of_unity(-((2 * COLS * t) as i64)),
            );
            let scale = mul(inv(N as u32), root_of_unity(-((COLS * t) as i64)));
            Ok(add(old, mul(sum, scale)))
        }
        _ => Err(Refusal::Shape),
    }
}

/// Succeeds if word `at` of the page is wrong. `leaf` opens it.
pub fn refute(roots: &Roots, spot: &Spot, at: usize, leaf: &Opening, proof: &Proof) -> Checked<()> {
    let kind = Page::of(spot.page % PAGES);
    let per_leaf = kind.leaf_words();
    if at >= N {
        return Err(Refusal::Shape);
    }
    let data = leaf.check(
        4 * per_leaf,
        at / per_leaf,
        kind.depth(),
        spot.pages[spot.page],
    )?;
    // A number that is not below `Q` is wrong whatever it stands for.
    if word(data, at % per_leaf) == expected(roots, spot, at, proof)? {
        return Err(Refusal::NothingWrong);
    }
    Ok(())
}

/// Shows that a rotation does not follow from its sums, or a sum from the one
/// before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SumProof {
    pub gate: Opening,
    /// One leaf of each ciphertext the gate reads.
    pub sources: Vec<Opening>,
    /// The key-switching key's leaf, for a chunk.
    pub key: Option<Opening>,
}

struct Read {
    weight: i64,
    /// The first leaf of the ciphertext, the depth and the root.
    first: usize,
    depth: usize,
    root: Hash,
    bit: usize,
}

fn reads(roots: &Roots, gate: usize, opening: &Opening) -> Checked<(i64, Vec<Read>)> {
    let data = opening.check(GATE_BYTES, gate, GATE_DEPTH, roots.circuit)?;
    let mut out = Vec::new();
    for r in data[1..].chunks(6) {
        let number = u16::from_le_bytes([r[2], r[3]]) as usize;
        let (first, depth, root) = match r[1] {
            0 => break,
            1 => (number * 64, 10, roots.inputs),
            _ => (((number << SEGMENT_DEPTH) + SEGMENTS) * 64, 21, roots.trace),
        };
        out.push(Read {
            weight: r[0] as i64 - 8,
            first,
            depth,
            root,
            bit: u16::from_le_bytes([r[4], r[5]]) as usize,
        });
    }
    Ok((data[0] as i64 - 8, out))
}

/// Succeeds if chunk `chunk` of rotation `m` of the gate does not lead from
/// `sums[chunk - 1]` to `sums[chunk]`. Chunk `CHUNKS` is the last step, from
/// the last sum to the rotation `value`.
pub fn refute_sum(
    roots: &Roots,
    gate: usize,
    m: usize,
    value: u32,
    sums: &[u8],
    chunk: usize,
    proof: &SumProof,
) -> Checked<()> {
    let (constant, reads) = reads(roots, gate, &proof.gate)?;
    let before = if chunk == 0 {
        0
    } else {
        residue(word(sums, chunk - 1))
    };
    if chunk == CHUNKS {
        let mut last = before;
        if m == SMALL_N {
            if proof.sources.len() != reads.len() {
                return Err(Refusal::Shape);
            }
            last = add(last, mul(from_signed(constant), MU));
            for (r, o) in reads.iter().zip(&proof.sources) {
                let index = r.first + column_index(K, r.bit % COLS);
                let data = o.check(4 * RADIX, index, r.depth, r.root)?;
                let body = residue(word(data, r.bit / COLS));
                last = add(last, mul(from_signed(r.weight), body));
            }
        }
        return if to_rotation(last) == value {
            Err(Refusal::NothingWrong)
        } else {
            Ok(())
        };
    }
    if chunk > CHUNKS || proof.sources.len() != reads.len() {
        return Err(Refusal::Shape);
    }
    let (u, rho) = (chunk / COLS, chunk % COLS);
    let key = proof.key.as_ref().ok_or(Refusal::Shape)?;
    let key = key.check(4 * KSK_LEAF, m * CHUNKS + chunk, KSK_DEPTH, roots.ksk)?;
    let mut columns = Vec::new();
    for (r, o) in reads.iter().zip(&proof.sources) {
        let column = (r.bit + N - rho) % COLS;
        let index = r.first + column_index(u, column);
        columns.push(o.check(4 * RADIX, index, r.depth, r.root)?);
    }
    let mut sum = before;
    for tau in 0..RADIX {
        let i = rho + COLS * tau;
        let mut x = 0;
        for (r, data) in reads.iter().zip(&columns) {
            // The extracted mask: from `bit - i`, negated if it wraps.
            let from = (r.bit + N - i) % N;
            let a = residue(word(data, from / COLS));
            let a = if i <= r.bit { a } else { neg(a) };
            x = add(x, mul(from_signed(r.weight), a));
        }
        for j in 0..KS_L {
            let d = digit(x, j, KS_BITS, KS_DROP, KS_L as u32);
            sum = sub(sum, mul(d, word(key, tau * KS_L + j)));
        }
    }
    if word(sums, chunk) == sum {
        Err(Refusal::NothingWrong)
    } else {
        Ok(())
    }
}
