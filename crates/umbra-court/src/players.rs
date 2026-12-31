//! The two sides of a dispute.

use crate::check::{Before, Opening, Proof, Roots, SumProof};
use crate::court::{Move, Refutation, Turn};
use crate::gate::{first_accumulator, Rotations, Source};
use crate::merkle::{self, path, Hash, EMPTY};
use crate::params::*;
use crate::scheme::{RingCt, CHUNKS};
use crate::trace::*;

impl Roots {
    pub fn new(job: &Job, keys: &KeyTrees, trace: Hash) -> Self {
        Roots {
            circuit: merkle::root(job.circuit.leaves()),
            inputs: merkle::root(inputs_leaves(job.inputs)),
            bsk: merkle::root(keys.bsk.clone()),
            ksk: merkle::root(keys.ksk.clone()),
            trace,
        }
    }
}

fn concat(hashes: &[Hash]) -> Vec<u8> {
    hashes.concat()
}

fn bytes_opening(bytes: &[u8], leaf: usize, index: usize) -> Opening {
    Opening {
        data: bytes[index * leaf..(index + 1) * leaf].to_vec(),
        path: path(page_leaves(bytes, leaf), index),
    }
}

/// A worker and what it computed, true or not.
pub struct Worker<'a> {
    pub job: &'a Job<'a>,
    pub trace: Trace,
    pub lies: Vec<Lie>,
}

impl Worker<'_> {
    /// The bytes the contract asks for. `None` if it is not the worker's turn.
    pub fn show(&self, turn: &Turn) -> Option<Move> {
        let lie = |gate: usize| lie_about(&self.lies, gate);
        let bytes = match turn {
            Turn::ShowGates => concat(&self.trace.gate_roots()),
            Turn::ShowSegments { gate, .. } => concat(&self.trace.gates[*gate].nodes),
            Turn::ShowPages { gate, segment, .. } => {
                let pages = self.pages(*gate, *segment, lie(*gate));
                concat(&page_roots(&pages))
            }
            Turn::ShowPage {
                gate,
                segment,
                page,
                ..
            } => words(&self.pages(*gate, *segment, lie(*gate))[*page]),
            Turn::ShowRotations { gate, .. } => rotation_bytes(&self.trace.gates[*gate].rotations),
            Turn::ShowSums { gate, rotation, .. } => {
                let operands = self.job.operands(*gate, |g| &self.trace.gates[g].result);
                words(&self.job.sums(&operands, *rotation, lie(*gate)).0)
            }
            _ => return None,
        };
        Some(Move::Show(bytes))
    }

    fn pages(&self, gate: usize, segment: usize, lie: Option<Lie>) -> Vec<Vec<u32>> {
        let rotations = &self.trace.gates[gate].rotations;
        let mut acc = accumulator_before(self.job, rotations, segment, lie);
        self.job.explain(&mut acc, rotations, segment - 1, lie)
    }
}

fn page_roots(pages: &[Vec<u32>]) -> Vec<Hash> {
    pages
        .iter()
        .enumerate()
        .map(|(p, w)| page_root(p, w))
        .collect()
}

/// The accumulator that segment `segment` (from 1) starts from.
fn accumulator_before(
    job: &Job,
    rotations: &Rotations,
    segment: usize,
    lie: Option<Lie>,
) -> Box<RingCt> {
    let mut acc = first_accumulator(rotations[SMALL_N]);
    for s in 0..segment - 1 {
        match lie.map(|l| l.place) {
            Some(place) if place.segment() == Some(s) => {
                job.explain(&mut acc, rotations, s, lie);
            }
            _ => job.eval.segment(&mut acc, rotations, s),
        }
    }
    acc
}

/// What a challenger does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Move(Move),
    Refute(Refutation),
    /// The worker's claim holds up: there is nothing to dispute.
    Nothing,
}

/// Somebody who ran the job too. `trace` is their own.
pub struct Watcher<'a> {
    pub job: &'a Job<'a>,
    pub keys: &'a KeyTrees,
    pub trace: &'a Trace,
}

/// What the worker has shown so far, which anyone reads off the chain.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub gates: Vec<Hash>,
    pub segments: Vec<Hash>,
    pub last: Vec<u8>,
    pub pages: Vec<u8>,
}

impl Shown {
    /// Notes what `step` showed in answer to `turn`.
    pub fn note(&mut self, turn: &Turn, step: &Move) {
        let Move::Show(bytes) = step else { return };
        let hashes = || bytes.chunks(32).map(|c| c.try_into().expect("32 bytes"));
        match turn {
            Turn::ShowGates => self.gates = hashes().collect(),
            Turn::ShowSegments { .. } => self.segments = hashes().collect(),
            Turn::ShowPages { .. } => self.pages.clone_from(bytes),
            _ => {}
        }
        self.last.clone_from(bytes);
    }
}

fn first_difference<T: PartialEq>(a: &[T], b: &[T]) -> Option<usize> {
    a.iter().zip(b).position(|(x, y)| x != y)
}

impl Watcher<'_> {
    pub fn reply(&self, turn: &Turn, shown: &Shown) -> Reply {
        self.next(turn, shown).unwrap_or(Reply::Nothing)
    }

    fn next(&self, turn: &Turn, shown: &Shown) -> Option<Reply> {
        let (job, own) = (self.job, self.trace);
        Some(match *turn {
            Turn::PickGate => {
                let index = first_difference(&shown.gates, &own.gate_roots())?;
                let (child, path_up) = (shown.gates[index], path(shown.gates.clone(), index));
                let specs = job.circuit.leaves();
                if (child == EMPTY) != (specs[index] == EMPTY) {
                    return Some(Reply::Refute(Refutation::GateShape {
                        index,
                        child,
                        path: path_up,
                        spec: specs[index],
                        spec_path: path(specs, index),
                    }));
                }
                Reply::Move(Move::Pick {
                    index,
                    child,
                    path: path_up,
                })
            }
            Turn::PickSegment { gate, .. } => {
                let index = first_difference(&shown.segments, &own.gates[gate].nodes)?;
                let (child, path) = (shown.segments[index], path(shown.segments.clone(), index));
                if (child == EMPTY) != (index > SEGMENTS) {
                    return Some(Reply::Refute(Refutation::SegmentShape {
                        index,
                        child,
                        path,
                    }));
                }
                Reply::Move(Move::Pick { index, child, path })
            }
            Turn::PickPage { gate, segment, .. } => {
                let honest = concat(&page_roots(&self.pages(gate, segment)));
                let same = |(x, y): (&[u8], &[u8])| x != y;
                let index = shown
                    .pages
                    .chunks(32)
                    .zip(honest.chunks(32))
                    .position(same)?;
                Reply::Move(Move::PickPage {
                    index,
                    pages: shown.pages.clone(),
                })
            }
            Turn::ProveWord {
                gate,
                segment,
                page,
                ..
            } => {
                let pages = self.pages(gate, segment);
                let honest = words(&pages[page]);
                let at = first_difference(&shown.last, &honest)? / 4;
                let leaf_words = Page::of(page % PAGES).leaf_words();
                Reply::Refute(Refutation::Word {
                    at,
                    leaf: bytes_opening(&shown.last, 4 * leaf_words, at / leaf_words),
                    pages: shown.pages.clone(),
                    proof: self.word_proof(shown, gate, segment, page, at, &pages),
                })
            }
            Turn::PickRotation { gate, .. } => {
                let honest = rotation_bytes(&own.gates[gate].rotations);
                let index = first_difference(&shown.last, &honest)? / 2;
                let leaf = bytes_opening(&shown.last, ROTATION_LEAF, index / (ROTATION_LEAF / 2));
                if index > SMALL_N {
                    return Some(Reply::Refute(Refutation::UnusedRotation { index, leaf }));
                }
                Reply::Move(Move::PickRotation { index, leaf })
            }
            Turn::ProveSum { gate, rotation, .. } => {
                let operands = job.operands(gate, |g| &own.gates[g].result);
                let honest = words(&job.sums(&operands, rotation, None).0);
                let chunk = first_difference(&shown.last, &honest).map_or(CHUNKS, |b| b / 4);
                Reply::Refute(Refutation::Sum {
                    chunk,
                    sums: shown.last.clone(),
                    proof: self.sum_proof(shown, gate, rotation, chunk),
                })
            }
            _ => return None,
        })
    }

    pub fn pages(&self, gate: usize, segment: usize) -> Vec<Vec<u32>> {
        let rotations = &self.trace.gates[gate].rotations;
        let mut acc = accumulator_before(self.job, rotations, segment, None);
        self.job.explain(&mut acc, rotations, segment - 1, None)
    }

    /// The way from node `segment` of `gate` to the worker's root. Everything
    /// up to the first difference is the same in both trees, and the worker
    /// has shown every sibling above it.
    fn node_path(&self, shown: &Shown, gate: usize, segment: usize, disputed: usize) -> Vec<Hash> {
        let nodes = if gate == disputed {
            shown.segments.clone()
        } else {
            self.trace.gates[gate].nodes.clone()
        };
        let mut up = path(nodes, segment);
        up.extend(path(shown.gates.clone(), gate));
        up
    }

    fn rotation_opening(&self, shown: &Shown, gate: usize, m: usize) -> Opening {
        let bytes = rotation_bytes(&self.trace.gates[gate].rotations);
        let mut o = bytes_opening(&bytes, ROTATION_LEAF, m / (ROTATION_LEAF / 2));
        o.path.extend(self.node_path(shown, gate, 0, gate));
        o
    }

    fn ct_opening(ct: &RingCt, u: usize, column: usize) -> Opening {
        let data = &columns(&ct[u])[column * RADIX..(column + 1) * RADIX];
        Opening {
            data: words(data),
            path: path(ct_leaves(ct), u * COLS + column),
        }
    }

    /// Opens what word `at` of a page depends on, right or wrong. `pages` are
    /// all the segment's pages.
    pub fn word_proof(
        &self,
        shown: &Shown,
        gate: usize,
        segment: usize,
        page: usize,
        at: usize,
        pages: &[Vec<u32>],
    ) -> Proof {
        let rotations = &self.trace.gates[gate].rotations;
        let (in_segment, number) = (page / PAGES, page % PAGES);
        let step = (segment - 1) * STRIDE + in_segment;
        let page_opening = |number: usize, leaf: usize| {
            let kind = Page::of(number);
            let bytes = words(&pages[in_segment * PAGES + number]);
            bytes_opening(&bytes, 4 * kind.leaf_words(), leaf)
        };
        let before = |u: usize, wanted: &[usize]| {
            if step == 0 {
                return Before::Start(self.rotation_opening(shown, gate, SMALL_N));
            }
            if in_segment > 0 {
                let old = words(&pages[in_segment * PAGES - POLYS + u]);
                let open = |&c: &usize| bytes_opening(&old, 4 * RADIX, c);
                return Before::Page(wanted.iter().map(open).collect());
            }
            let acc = accumulator_before(self.job, rotations, segment, None);
            let up = self.node_path(shown, gate, segment - 1, gate);
            let open = |&c: &usize| {
                let mut o = Self::ct_opening(&acc, u, c);
                o.path.extend(&up);
                o
            };
            Before::Trace(wanted.iter().map(open).collect())
        };
        match Page::of(number) {
            Page::Half(row) => {
                let c = at % COLS;
                let from = (c + 2 * N - rotations[step] as usize) % COLS;
                Proof::Half {
                    rotation: self.rotation_opening(shown, gate, step),
                    before: before(row / L, &[c, from]),
                }
            }
            Page::Product(_) => {
                let (r, s) = (at / COLS, at % COLS);
                let k = r + RADIX * s;
                Proof::Product {
                    halves: (0..ROWS).map(|row| page_opening(row, r)).collect(),
                    key: Opening {
                        data: words(self.job.key.bsk_leaf(step, k)),
                        path: path(self.keys.bsk.clone(), step * N + k),
                    },
                }
            }
            Page::HalfBack(v) => Proof::HalfBack {
                product: page_opening(ROWS + v, at % RADIX),
            },
            Page::Accumulator(v) => Proof::Accumulator {
                back: page_opening(ROWS + POLYS + v, at / RADIX),
                before: before(v, &[at / RADIX]),
            },
        }
    }

    /// The same for chunk `chunk` of rotation `m`.
    pub fn sum_proof(&self, shown: &Shown, gate: usize, m: usize, chunk: usize) -> SumProof {
        let spec = &self.job.circuit.gates[gate];
        let wants_sources = chunk < CHUNKS || m == SMALL_N;
        let source = |&(_, source): &(i8, Source)| {
            let (ct, bit) = match source {
                Source::Input { ct, bit } => (&*self.job.inputs[ct], bit),
                Source::Gate(g) => (&*self.trace.gates[g].result, 0),
            };
            let (u, column) = if chunk == CHUNKS {
                (K, bit % COLS)
            } else {
                (chunk / COLS, (bit + N - chunk % COLS) % COLS)
            };
            let mut o = Self::ct_opening(ct, u, column);
            match source {
                Source::Input { ct, .. } => o.path.extend(path(inputs_leaves(self.job.inputs), ct)),
                Source::Gate(g) => o.path.extend(self.node_path(shown, g, SEGMENTS, gate)),
            }
            o
        };
        SumProof {
            gate: Opening {
                data: spec.encode().to_vec(),
                path: path(self.job.circuit.leaves(), gate),
            },
            sources: if wants_sources {
                spec.refs.iter().map(source).collect()
            } else {
                Vec::new()
            },
            key: (chunk < CHUNKS).then(|| Opening {
                data: words(self.job.key.ksk_leaf(m, chunk)),
                path: path(self.keys.ksk.clone(), m * CHUNKS + chunk),
            }),
        }
    }
}

/// How a dispute between a worker and an honest watcher went.
#[derive(Clone, Debug)]
pub struct Dispute {
    pub moves: Vec<(Turn, Move)>,
    /// The last turn and what ended it, if the worker lost.
    pub end: Option<(Turn, Refutation)>,
}

/// Plays a dispute to its end. Panics if either side breaks the rules, which
/// neither does here.
pub fn dispute(roots: &Roots, worker: &Worker, watcher: &Watcher) -> Dispute {
    let mut turn = Turn::ShowGates;
    let mut shown = Shown::default();
    let mut moves = Vec::new();
    loop {
        let step = if turn.is_workers() {
            worker.show(&turn).expect("it is the worker's turn")
        } else {
            match watcher.reply(&turn, &shown) {
                Reply::Move(step) => step,
                Reply::Refute(refutation) => {
                    crate::court::settle(roots, &turn, &refutation).expect("the proof holds");
                    return Dispute {
                        moves,
                        end: Some((turn, refutation)),
                    };
                }
                Reply::Nothing => return Dispute { moves, end: None },
            }
        };
        let after = crate::court::play(roots, &turn, &step).expect("the move is allowed");
        shown.note(&turn, &step);
        moves.push((turn, step));
        turn = after;
    }
}
