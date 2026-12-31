//! What a worker commits to.
//!
//! A gate's subtree holds the hash of its rotations and then the accumulator
//! after every `STRIDE` steps. The tree over the gates has one root, and that
//! root is all a worker posts. What happened between two accumulators is not
//! hashed at all: the worker works it out again if someone asks (`explain`).
//!
//! Numbers are laid out for whoever checks them. A page is one polynomial, cut
//! into leaves that hold exactly what one later sum reads.

use crate::circuit::Circuit;
use crate::field::{add, from_signed, inv, mul, pow, psi};
use crate::gate::{first_accumulator, ring_digit, turned_minus};
use crate::gate::{Evaluator, Operands, Rotations, Source};
use crate::merkle::{self, Hash};
use crate::params::*;
use crate::scheme::{EvalKey, Poly, RingCt, BSK_LEAF, CHUNKS};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;

/// Pages of one CMUX step: a half-transformed polynomial for each key row, the
/// products, the half-inverted products, and the new accumulator.
pub const PAGES: usize = ROWS + 3 * POLYS;

/// Pages of one segment.
pub const SEGMENT_PAGES: usize = PAGES * STRIDE;

/// What a page of a step is, and which polynomial of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Half(usize),
    Product(usize),
    HalfBack(usize),
    Accumulator(usize),
}

impl Page {
    pub fn of(number: usize) -> Page {
        match number {
            n if n < ROWS => Page::Half(n),
            n if n < ROWS + POLYS => Page::Product(n - ROWS),
            n if n < ROWS + 2 * POLYS => Page::HalfBack(n - ROWS - POLYS),
            n if n < PAGES => Page::Accumulator(n - ROWS - 2 * POLYS),
            _ => panic!("a step has {PAGES} pages"),
        }
    }

    /// Numbers in one leaf, and the depth of the tree over the leaves.
    pub fn leaf_words(self) -> usize {
        match self {
            Page::Half(_) | Page::Product(_) => COLS,
            Page::HalfBack(_) | Page::Accumulator(_) => RADIX,
        }
    }

    pub fn depth(self) -> usize {
        (N / self.leaf_words()).trailing_zeros() as usize
    }
}

pub fn words(data: &[u32]) -> Vec<u8> {
    data.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The leaves of a page given as bytes.
pub fn page_leaves(bytes: &[u8], leaf_bytes: usize) -> Vec<Hash> {
    bytes.chunks(leaf_bytes).map(merkle::leaf).collect()
}

/// A polynomial of an accumulator or a ciphertext, column by column.
pub fn columns(p: &Poly) -> Vec<u32> {
    (0..COLS)
        .flat_map(|c| (0..RADIX).map(move |t| p[c + COLS * t]))
        .collect()
}

/// Leaves of a whole ring ciphertext, polynomial after polynomial.
pub fn ct_leaves(ct: &RingCt) -> Vec<Hash> {
    let mut leaves = Vec::with_capacity(POLYS * COLS);
    let mut bytes = [0u8; 4 * RADIX];
    for p in ct {
        for c in 0..COLS {
            for t in 0..RADIX {
                bytes[4 * t..4 * t + 4].copy_from_slice(&p[c + COLS * t].to_le_bytes());
            }
            leaves.push(merkle::leaf(&bytes));
        }
    }
    leaves
}

pub fn ct_root(ct: &RingCt) -> Hash {
    merkle::root(ct_leaves(ct))
}

/// Rotations as the bytes of their page: 1,024 places of two bytes.
pub fn rotation_bytes(rotations: &[u32]) -> Vec<u8> {
    let mut out = vec![0; ROTATION_BYTES];
    for (to, &r) in out.chunks_mut(2).zip(rotations) {
        to.copy_from_slice(&(r as u16).to_le_bytes());
    }
    out
}

pub const ROTATION_BYTES: usize = 2048;
pub const ROTATION_LEAF: usize = 128;

pub fn inputs_leaves(inputs: &[Box<RingCt>]) -> Vec<Hash> {
    merkle::pad(inputs.iter().map(|ct| ct_root(ct)).collect(), INPUT_DEPTH)
}

/// The evaluation key's trees, which only a dispute opens.
pub struct KeyTrees {
    pub bsk: Vec<Hash>,
    pub ksk: Vec<Hash>,
}

/// Depths of those trees.
pub const BSK_DEPTH: usize = 19;
pub const KSK_DEPTH: usize = 16;

impl KeyTrees {
    pub fn new(key: &EvalKey) -> Self {
        let bsk: Vec<Hash> = (0..SMALL_N * N)
            .map(|at| merkle::leaf(&words(&key.bsk[at * BSK_LEAF..(at + 1) * BSK_LEAF])))
            .collect();
        let ksk = (0..(SMALL_N + 1) * CHUNKS)
            .map(|at| merkle::leaf(&words(key.ksk_leaf(at / CHUNKS, at % CHUNKS))))
            .collect();
        KeyTrees {
            bsk: merkle::pad(bsk, BSK_DEPTH),
            ksk: merkle::pad(ksk, KSK_DEPTH),
        }
    }
}

/// One wrong number, planted for a demonstration or a test. Everything after
/// it is computed honestly from the wrong value, which is the best a cheat can
/// do: each later step then checks out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lie {
    pub gate: usize,
    pub place: Place,
    /// Added to the number. For a result, the message put in its place.
    pub by: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Word `word` of page `page` of CMUX step `step`.
    Word {
        step: usize,
        page: usize,
        word: usize,
    },
    /// The running sum of rotation `rotation` after key-switching chunk
    /// `chunk`.
    Sum { rotation: usize, chunk: usize },
    /// Rotation `rotation` itself.
    Rotation { rotation: usize },
    /// The gate's result, swapped for a ciphertext of the worker's own making.
    /// It takes no key to make one that decrypts as the worker likes.
    Result,
}

impl Place {
    /// The segment, from 0, whose steps have the wrong number in them.
    pub(crate) fn segment(self) -> Option<usize> {
        match self {
            Place::Word { step, .. } => Some(step / STRIDE),
            Place::Result => Some(SEGMENTS - 1),
            Place::Sum { .. } | Place::Rotation { .. } => None,
        }
    }
}

/// The lie about gate `gate`, if there is one.
pub fn lie_about(lies: &[Lie], gate: usize) -> Option<Lie> {
    lies.iter().copied().find(|l| l.gate == gate)
}

/// One gate as computed.
#[derive(Clone)]
pub struct GateTrace {
    pub rotations: Rotations,
    /// `2^SEGMENT_DEPTH` nodes: the rotations, the accumulators, then empty.
    pub nodes: Vec<Hash>,
    pub root: Hash,
    pub result: Box<RingCt>,
}

#[derive(Clone)]
pub struct Trace {
    pub gates: Vec<GateTrace>,
    pub root: Hash,
}

impl Trace {
    pub fn new(gates: Vec<GateTrace>) -> Self {
        let roots = merkle::pad(gates.iter().map(|g| g.root).collect(), GATE_DEPTH);
        Trace {
            root: merkle::root(roots),
            gates,
        }
    }

    pub fn gate_roots(&self) -> Vec<Hash> {
        merkle::pad(self.gates.iter().map(|g| g.root).collect(), GATE_DEPTH)
    }

    pub fn outputs(&self, circuit: &Circuit) -> Vec<&RingCt> {
        circuit
            .outputs
            .iter()
            .map(|&g| &*self.gates[g].result)
            .collect()
    }
}

/// Everything a worker needs, and everything a watcher needs to check it: the
/// job is public.
pub struct Job<'a> {
    pub circuit: &'a Circuit,
    pub inputs: &'a [Box<RingCt>],
    pub eval: &'a Evaluator,
    pub key: &'a EvalKey,
}

impl<'a> Job<'a> {
    pub fn operands<'b>(&'b self, gate: usize, done: impl Fn(usize) -> &'b RingCt) -> Operands<'b> {
        let gate = &self.circuit.gates[gate];
        let refs = gate.refs.iter().map(|&(w, source)| match source {
            Source::Input { ct, bit } => (w, &*self.inputs[ct], bit),
            Source::Gate(g) => (w, done(g), 0),
        });
        Operands {
            constant: gate.constant,
            refs: refs.collect(),
        }
    }

    /// Runs the job on `threads` threads. `progress` hears of each gate.
    pub fn run(&self, threads: usize, lies: &[Lie], progress: &(dyn Fn(usize) + Sync)) -> Trace {
        let count = self.circuit.gates.len();
        let slots: Vec<OnceLock<GateTrace>> = (0..count).map(|_| OnceLock::new()).collect();
        let finished = AtomicUsize::new(0);
        for layer in self.circuit.layers() {
            let next = AtomicUsize::new(0);
            let work = || {
                while let Some(&g) = layer.get(next.fetch_add(1, Relaxed)) {
                    let done = |g: usize| &*slots[g].get().expect("earlier layers are done").result;
                    let trace = self.run_gate(&self.operands(g, done), lie_about(lies, g));
                    assert!(slots[g].set(trace).is_ok());
                    progress(finished.fetch_add(1, Relaxed) + 1);
                }
            };
            if threads <= 1 || layer.len() == 1 {
                work();
            } else {
                std::thread::scope(|s| {
                    for _ in 0..threads.min(layer.len()) {
                        s.spawn(work);
                    }
                });
            }
        }
        Trace::new(slots.into_iter().filter_map(OnceLock::into_inner).collect())
    }

    pub fn run_gate(&self, operands: &Operands, lie: Option<Lie>) -> GateTrace {
        let mut rotations = self.eval.rotations(operands);
        match lie.map(|l| (l.place, l.by)) {
            Some((Place::Rotation { rotation }, by)) => {
                rotations[rotation] = (rotations[rotation] + by) % (2 * N as u32);
            }
            Some((Place::Sum { rotation, .. }, _)) => {
                rotations[rotation] = self.sums(operands, rotation, lie).1;
            }
            _ => {}
        }
        let mut nodes = Vec::with_capacity(1 << SEGMENT_DEPTH);
        nodes.push(merkle::root(page_leaves(
            &rotation_bytes(&rotations),
            ROTATION_LEAF,
        )));
        let mut acc = first_accumulator(rotations[SMALL_N]);
        for s in 0..SEGMENTS {
            match lie.map(|l| l.place) {
                Some(place) if place.segment() == Some(s) => {
                    self.explain(&mut acc, &rotations, s, lie);
                }
                _ => self.eval.segment(&mut acc, &rotations, s),
            }
            nodes.push(ct_root(&acc));
        }
        let nodes = merkle::pad(nodes, SEGMENT_DEPTH);
        GateTrace {
            rotations,
            root: merkle::root(nodes.clone()),
            nodes,
            result: acc,
        }
    }

    /// The running sums behind rotation `rotation`, one after each chunk, and
    /// the rotation they give.
    pub fn sums(&self, operands: &Operands, rotation: usize, lie: Option<Lie>) -> (Vec<u32>, u32) {
        let mut sum = 0;
        let mut sums = Vec::with_capacity(CHUNKS);
        for chunk in 0..CHUNKS {
            let key = self.key.ksk_leaf(rotation, chunk);
            for tau in 0..RADIX {
                let x = operands.mask(chunk / COLS, chunk % COLS + COLS * tau);
                for j in 0..KS_L {
                    let d = from_signed(-crate::gate::switch_digit(x, j) as i64);
                    sum = add(sum, mul(d, key[tau * KS_L + j]));
                }
            }
            if let Some(Lie { place, by, .. }) = lie {
                if place == (Place::Sum { rotation, chunk }) {
                    sum = add(sum, by);
                }
            }
            sums.push(sum);
        }
        let last = if rotation == SMALL_N {
            add(sum, operands.body())
        } else {
            sum
        };
        (sums, crate::gate::to_rotation(last))
    }

    /// Runs segment `segment` the slow way and returns all its pages.
    pub fn explain(
        &self,
        acc: &mut RingCt,
        rotations: &[u32],
        segment: usize,
        lie: Option<Lie>,
    ) -> Vec<Vec<u32>> {
        let t = Powers::get();
        let mut pages: Vec<Vec<u32>> = Vec::with_capacity(SEGMENT_PAGES);
        for step in segment * STRIDE..(segment + 1) * STRIDE {
            let first = pages.len();
            let keep = |mut page: Vec<u32>, pages: &mut Vec<Vec<u32>>| {
                let number = pages.len() - first;
                match lie.map(|l| (l.place, l.by)) {
                    Some((
                        Place::Word {
                            step: s,
                            page: p,
                            word,
                        },
                        by,
                    )) if (s, p) == (step, number) => {
                        page[word] = add(page[word], by);
                    }
                    Some((Place::Result, message))
                        if step == SMALL_N - 1 && number >= PAGES - POLYS =>
                    {
                        page.fill(0);
                        if number == PAGES - 1 {
                            page[0] = message;
                        }
                    }
                    _ => {}
                }
                pages.push(page);
            };
            for row in 0..ROWS {
                let (u, j) = (row / L, row % L);
                let digits: Vec<u32> = (0..N)
                    .map(|i| {
                        from_signed(ring_digit(turned_minus(&acc[u], rotations[step], i), j) as i64)
                    })
                    .collect();
                let page = (0..N).map(|w| {
                    let (r, c) = (w / COLS, w % COLS);
                    (0..RADIX).fold(0, |sum, t2| {
                        let power = COLS * (2 * r + 1) * t2;
                        add(sum, mul(digits[c + COLS * t2], t.psi[power % (2 * N)]))
                    })
                });
                keep(page.collect(), &mut pages);
            }
            let values: Vec<Vec<u32>> = (0..ROWS)
                .map(|row| {
                    let half = &pages[first + row];
                    let at = |w: usize| {
                        let k = w / COLS + RADIX * (w % COLS);
                        let line = &half[w / COLS * COLS..][..COLS];
                        line.iter().enumerate().fold(0, |sum, (c, &x)| {
                            add(sum, mul(x, t.psi[(2 * k + 1) * c % (2 * N)]))
                        })
                    };
                    (0..N).map(at).collect()
                })
                .collect();
            for v in 0..POLYS {
                let page = (0..N).map(|w| {
                    let key = self.key.bsk_leaf(step, w / COLS + RADIX * (w % COLS));
                    (0..ROWS).fold(0, |sum, row| {
                        add(sum, mul(values[row][w], key[row * POLYS + v]))
                    })
                });
                keep(page.collect(), &mut pages);
            }
            for v in 0..POLYS {
                let product = pages[first + ROWS + v].clone();
                let page = (0..N).map(|w| {
                    let (c, r) = (w / RADIX, w % RADIX);
                    (0..COLS).fold(0, |sum, s| {
                        let power = (2 * (r + RADIX * s) + 1) * c;
                        add(sum, mul(product[r * COLS + s], t.psi_inv[power % (2 * N)]))
                    })
                });
                keep(page.collect(), &mut pages);
            }
            for v in 0..POLYS {
                let back = pages[first + ROWS + POLYS + v].clone();
                let page = (0..N).map(|w| {
                    let (c, t2) = (w / RADIX, w % RADIX);
                    let sum = (0..RADIX).fold(0, |sum, r| {
                        let power = COLS * (2 * r + 1) * t2;
                        add(sum, mul(back[c * RADIX + r], t.psi_inv[power % (2 * N)]))
                    });
                    add(acc[v][c + COLS * t2], mul(sum, t.scale))
                });
                keep(page.collect(), &mut pages);
            }
            for v in 0..POLYS {
                let page = &pages[first + ROWS + 2 * POLYS + v];
                for (w, &x) in page.iter().enumerate() {
                    acc[v][w / RADIX + COLS * (w % RADIX)] = x;
                }
            }
        }
        pages
    }
}

struct Powers {
    psi: Vec<u32>,
    psi_inv: Vec<u32>,
    scale: u32,
}

impl Powers {
    fn get() -> &'static Powers {
        static TABLES: OnceLock<Powers> = OnceLock::new();
        TABLES.get_or_init(|| {
            let table = |x| (0..2 * N as u64).map(|e| pow(x, e)).collect();
            Powers {
                psi: table(psi()),
                psi_inv: table(inv(psi())),
                scale: inv(N as u32),
            }
        })
    }
}

/// The root of a segment page.
pub fn page_root(number: usize, page: &[u32]) -> Hash {
    let leaf_bytes = 4 * Page::of(number % PAGES).leaf_words();
    merkle::root(page_leaves(&words(page), leaf_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::circuit::Auction;
    use crate::scheme::{Randomness, SecretKey};

    #[test]
    fn the_slow_way_gives_the_same_bytes() {
        let mut rng = Randomness::from_seed([5; 32]);
        let sk = SecretKey::generate(&mut rng);
        let pk = sk.public_key(&mut rng);
        let key = sk.eval_key(&mut rng);
        let eval = Evaluator::new(&key);
        let auction = Auction::new(2, 2, 0);
        let inputs = [2, 3].map(|b| pk.encrypt(&auction.bid(b), &mut rng));
        let job = Job {
            circuit: &auction.circuit,
            inputs: &inputs,
            eval: &eval,
            key: &key,
        };
        let trace = job.run(4, &[], &|_| {});
        let answer: Vec<bool> = trace
            .outputs(&auction.circuit)
            .iter()
            .map(|ct| sk.decrypt(ct, 0))
            .collect();
        assert_eq!(auction.read(&answer), (2, 3));

        let gate = auction.circuit.gates.len() - 1;
        let operands = job.operands(gate, |g| &trace.gates[g].result);
        let made = &trace.gates[gate];
        for m in [0, 1, SMALL_N - 1, SMALL_N] {
            assert_eq!(job.sums(&operands, m, None).1, made.rotations[m]);
        }
        let mut acc = first_accumulator(made.rotations[SMALL_N]);
        for s in 0..3 {
            let pages = job.explain(&mut acc, &made.rotations, s, None);
            assert_eq!(pages.len(), SEGMENT_PAGES);
            assert_eq!(ct_root(&acc), made.nodes[s + 1]);
            let last: Vec<Hash> = (SEGMENT_PAGES - POLYS..SEGMENT_PAGES)
                .map(|p| page_root(p, &pages[p]))
                .collect();
            assert_eq!(merkle::root(last), made.nodes[s + 1]);
        }
    }
}
