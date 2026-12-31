//! The contract's record and its moves.
//!
//! A worker claims a job by posting one hash and a bond. Anyone may dispute it
//! until the window closes. Then the two take turns: the worker shows the
//! children of the node in question, the challenger points at the first one
//! that is wrong. Three such rounds lead from the root of the whole job to one
//! polynomial, and the challenger opens the few leaves that show which of its
//! numbers is wrong. Whoever lets the clock run out loses.
//!
//! The reference for `contracts/cardano/lib/umbra_court/court.ak`.

use crate::check::{refute, refute_sum, Checked, Opening, Proof, Refusal, Roots, Spot, SumProof};
use crate::merkle::{self, fold, Hash, EMPTY};
use crate::params::*;
use crate::scheme::CHUNKS;
use crate::trace::{Page, PAGES, ROTATION_BYTES, ROTATION_LEAF, SEGMENT_PAGES};
use sha2::{Digest, Sha256};

/// Whose move it is, and what is on the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// The worker shows the roots of all gates.
    ShowGates,
    /// The challenger names a gate.
    PickGate,
    /// The worker shows the nodes of one gate.
    ShowSegments {
        gate: usize,
        node: Hash,
    },
    PickSegment {
        gate: usize,
        node: Hash,
    },
    /// The worker shows the page roots of one segment.
    ShowPages {
        gate: usize,
        segment: usize,
        node: Hash,
    },
    PickPage {
        gate: usize,
        segment: usize,
        pages: Hash,
    },
    /// The worker shows one page.
    ShowPage {
        gate: usize,
        segment: usize,
        pages: Hash,
        page: usize,
        node: Hash,
    },
    /// The challenger proves that a word of it is wrong.
    ProveWord {
        gate: usize,
        segment: usize,
        pages: Hash,
        page: usize,
    },
    /// The worker shows a gate's rotations.
    ShowRotations {
        gate: usize,
        node: Hash,
    },
    PickRotation {
        gate: usize,
        node: Hash,
    },
    /// The worker shows the running sums of one rotation.
    ShowSums {
        gate: usize,
        rotation: usize,
        value: u32,
    },
    /// The challenger proves that one of them is wrong.
    ProveSum {
        gate: usize,
        rotation: usize,
        value: u32,
        sums: Hash,
    },
}

impl Turn {
    pub fn is_workers(&self) -> bool {
        use Turn::*;
        matches!(
            self,
            ShowGates
                | ShowSegments { .. }
                | ShowPages { .. }
                | ShowPage { .. }
                | ShowRotations { .. }
                | ShowSums { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// The worker's side: always just the bytes asked for.
    Show(Vec<u8>),
    /// Child `index` of the node shown.
    Pick {
        index: usize,
        child: Hash,
        path: Vec<Hash>,
    },
    /// Page `index` of the list shown.
    PickPage { index: usize, pages: Vec<u8> },
    /// Rotation `index`, with its leaf.
    PickRotation { index: usize, leaf: Opening },
}

/// What ends a dispute in the challenger's favour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refutation {
    Word {
        at: usize,
        leaf: Opening,
        pages: Vec<u8>,
        proof: Proof,
    },
    Sum {
        chunk: usize,
        sums: Vec<u8>,
        proof: SumProof,
    },
    /// The trace has a gate where the circuit has none, or the other way round.
    /// `spec` is the circuit's leaf.
    GateShape {
        index: usize,
        child: Hash,
        path: Vec<Hash>,
        spec: Hash,
        spec_path: Vec<Hash>,
    },
    /// A node of a gate is missing, or there is one after the last segment.
    SegmentShape {
        index: usize,
        child: Hash,
        path: Vec<Hash>,
    },
    /// A rotation after the last is not zero.
    UnusedRotation { index: usize, leaf: Opening },
}

pub fn hash(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

fn nodes(bytes: &[u8], count: usize) -> Checked<Vec<Hash>> {
    if bytes.len() != 32 * count {
        return Err(Refusal::Shape);
    }
    let chunks = bytes.chunks(32);
    Ok(chunks.map(|c| c.try_into().expect("32 bytes")).collect())
}

fn must(ok: bool) -> Checked<()> {
    if ok {
        Ok(())
    } else {
        Err(Refusal::Opening)
    }
}

fn opens(child: Hash, index: usize, path: &[Hash], depth: usize, node: Hash) -> Checked<()> {
    must(fold(child, index, path, depth) == Some(node))
}

/// Root of a page of `bytes`, cut into leaves of `leaf` bytes.
fn page_root(bytes: &[u8], leaf: usize) -> Hash {
    merkle::root(crate::trace::page_leaves(bytes, leaf))
}

/// The turn after `turn` when `step` is played.
pub fn play(roots: &Roots, turn: &Turn, step: &Move) -> Checked<Turn> {
    match (turn.clone(), step) {
        (Turn::ShowGates, Move::Show(bytes)) => {
            must(merkle::root(nodes(bytes, MAX_GATES)?) == roots.trace)?;
            Ok(Turn::PickGate)
        }
        (Turn::PickGate, Move::Pick { index, child, path }) => {
            opens(*child, *index, path, GATE_DEPTH, roots.trace)?;
            // Nobody can show what is behind an empty place.
            must(*child != EMPTY)?;
            Ok(Turn::ShowSegments {
                gate: *index,
                node: *child,
            })
        }
        (Turn::ShowSegments { gate, node }, Move::Show(bytes)) => {
            must(merkle::root(nodes(bytes, 1 << SEGMENT_DEPTH)?) == node)?;
            Ok(Turn::PickSegment { gate, node })
        }
        (Turn::PickSegment { gate, node }, Move::Pick { index, child, path }) => {
            opens(*child, *index, path, SEGMENT_DEPTH, node)?;
            must(*child != EMPTY)?;
            match *index {
                0 => Ok(Turn::ShowRotations { gate, node: *child }),
                segment if segment <= SEGMENTS => Ok(Turn::ShowPages {
                    gate,
                    segment,
                    node: *child,
                }),
                _ => Err(Refusal::Shape),
            }
        }
        (
            Turn::ShowPages {
                gate,
                segment,
                node,
            },
            Move::Show(bytes),
        ) => {
            // The last four pages are the accumulator that was committed to.
            // The others are new, and the worker is bound to them from here.
            let list = nodes(bytes, SEGMENT_PAGES)?;
            must(merkle::root(list[SEGMENT_PAGES - POLYS..].to_vec()) == node)?;
            Ok(Turn::PickPage {
                gate,
                segment,
                pages: hash(bytes),
            })
        }
        (
            Turn::PickPage {
                gate,
                segment,
                pages,
            },
            Move::PickPage {
                index,
                pages: bytes,
            },
        ) => {
            must(hash(bytes) == pages)?;
            let node = *nodes(bytes, SEGMENT_PAGES)?
                .get(*index)
                .ok_or(Refusal::Shape)?;
            Ok(Turn::ShowPage {
                gate,
                segment,
                pages,
                page: *index,
                node,
            })
        }
        (
            Turn::ShowPage {
                gate,
                segment,
                pages,
                page,
                node,
            },
            Move::Show(bytes),
        ) => {
            let leaf = 4 * Page::of(page % PAGES).leaf_words();
            must(bytes.len() == 4 * N && page_root(bytes, leaf) == node)?;
            Ok(Turn::ProveWord {
                gate,
                segment,
                pages,
                page,
            })
        }
        (Turn::ShowRotations { gate, node }, Move::Show(bytes)) => {
            must(bytes.len() == ROTATION_BYTES && page_root(bytes, ROTATION_LEAF) == node)?;
            Ok(Turn::PickRotation { gate, node })
        }
        (Turn::PickRotation { gate, node }, Move::PickRotation { index, leaf }) => {
            if *index > SMALL_N {
                return Err(Refusal::Shape);
            }
            let value = rotation_of(node, *index, leaf)?;
            Ok(Turn::ShowSums {
                gate,
                rotation: *index,
                value,
            })
        }
        (
            Turn::ShowSums {
                gate,
                rotation,
                value,
            },
            Move::Show(bytes),
        ) => {
            must(bytes.len() == 4 * CHUNKS)?;
            Ok(Turn::ProveSum {
                gate,
                rotation,
                value,
                sums: hash(bytes),
            })
        }
        _ => Err(Refusal::Shape),
    }
}

/// Rotation `index` as the worker wrote it.
fn rotation_of(node: Hash, index: usize, leaf: &Opening) -> Checked<u32> {
    let per_leaf = ROTATION_LEAF / 2;
    must(leaf.data.len() == ROTATION_LEAF)?;
    opens(
        merkle::leaf(&leaf.data),
        index / per_leaf,
        &leaf.path,
        4,
        node,
    )?;
    let at = index % per_leaf * 2;
    Ok(u16::from_le_bytes([leaf.data[at], leaf.data[at + 1]]) as u32)
}

/// Succeeds if `refutation` shows that the worker's claim is false.
pub fn settle(roots: &Roots, turn: &Turn, refutation: &Refutation) -> Checked<()> {
    match (turn.clone(), refutation) {
        (
            Turn::ProveWord {
                gate,
                segment,
                pages,
                page,
            },
            Refutation::Word {
                at,
                leaf,
                pages: bytes,
                proof,
            },
        ) => {
            must(hash(bytes) == pages)?;
            let pages = nodes(bytes, SEGMENT_PAGES)?;
            let spot = Spot {
                gate,
                segment,
                pages: &pages,
                page,
            };
            refute(roots, &spot, *at, leaf, proof)
        }
        (
            Turn::ProveSum {
                gate,
                rotation,
                value,
                sums,
            },
            Refutation::Sum {
                chunk,
                sums: bytes,
                proof,
            },
        ) => {
            must(hash(bytes) == sums)?;
            refute_sum(roots, gate, rotation, value, bytes, *chunk, proof)
        }
        (
            Turn::PickGate,
            Refutation::GateShape {
                index,
                child,
                path,
                spec,
                spec_path,
            },
        ) => {
            opens(*child, *index, path, GATE_DEPTH, roots.trace)?;
            opens(*spec, *index, spec_path, GATE_DEPTH, roots.circuit)?;
            must((*child == EMPTY) != (*spec == EMPTY))
        }
        (Turn::PickSegment { node, .. }, Refutation::SegmentShape { index, child, path }) => {
            opens(*child, *index, path, SEGMENT_DEPTH, node)?;
            must((*child == EMPTY) != (*index > SEGMENTS))
        }
        (Turn::PickRotation { node, .. }, Refutation::UnusedRotation { index, leaf }) => {
            let value = rotation_of(node, *index, leaf)?;
            must(*index > SMALL_N && value != 0)
        }
        _ => Err(Refusal::Shape),
    }
}
