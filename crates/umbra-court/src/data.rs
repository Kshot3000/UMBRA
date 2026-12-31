//! Moves, turns and refutations as Plutus data: what goes into a transaction.

use crate::check::{Before, Opening, Proof, SumProof};
use crate::court::{Move, Refutation, Turn};
use crate::merkle::Hash;

/// Plutus data, already encoded as CBOR.
pub type Data = Vec<u8>;

fn head(major: u8, n: usize) -> Data {
    let m = major << 5;
    match n {
        0..=23 => vec![m | n as u8],
        24..=0xff => vec![m | 24, n as u8],
        0x100..=0xffff => [&[m | 25], &(n as u16).to_be_bytes()[..]].concat(),
        _ => [&[m | 26], &(n as u32).to_be_bytes()[..]].concat(),
    }
}

pub fn int(n: usize) -> Data {
    head(0, n)
}

/// The ledger takes strings of up to 64 bytes, so longer ones go in pieces.
pub fn bytes(b: &[u8]) -> Data {
    if b.len() <= 64 {
        return [head(2, b.len()), b.to_vec()].concat();
    }
    let pieces = b
        .chunks(64)
        .flat_map(|c| [head(2, c.len()), c.to_vec()].concat());
    [0x5f].into_iter().chain(pieces).chain([0xff]).collect()
}

fn list(items: impl IntoIterator<Item = Data>) -> Data {
    let items: Vec<_> = items.into_iter().collect();
    if items.is_empty() {
        return vec![0x80];
    }
    [vec![0x9f], items.concat(), vec![0xff]].concat()
}

/// Constructor `tag` (below 7) with its fields.
pub fn constr(tag: u8, fields: impl IntoIterator<Item = Data>) -> Data {
    [vec![0xd8, 121 + tag], list(fields)].concat()
}

fn path(p: &[Hash]) -> Data {
    list(p.iter().map(|h| bytes(h)))
}

fn opening(o: &Opening) -> Data {
    constr(0, [bytes(&o.data), path(&o.path)])
}

fn openings(o: &[Opening]) -> Data {
    list(o.iter().map(opening))
}

fn before(b: &Before) -> Data {
    match b {
        Before::Start(o) => constr(0, [opening(o)]),
        Before::Trace(o) => constr(1, [openings(o)]),
        Before::Page(o) => constr(2, [openings(o)]),
    }
}

fn proof(p: &Proof) -> Data {
    match p {
        Proof::Half {
            rotation,
            before: b,
        } => constr(0, [opening(rotation), before(b)]),
        Proof::Product { halves, key } => constr(1, [openings(halves), opening(key)]),
        Proof::HalfBack { product } => constr(2, [opening(product)]),
        Proof::Accumulator { back, before: b } => constr(3, [opening(back), before(b)]),
    }
}

fn sum_proof(p: &SumProof) -> Data {
    let key = match &p.key {
        Some(o) => constr(0, [opening(o)]),
        None => constr(1, []),
    };
    constr(0, [opening(&p.gate), openings(&p.sources), key])
}

pub fn refutation(r: &Refutation) -> Data {
    match r {
        Refutation::Word {
            at,
            leaf,
            pages,
            proof: p,
        } => constr(0, [int(*at), opening(leaf), bytes(pages), proof(p)]),
        Refutation::Sum {
            chunk,
            sums,
            proof: p,
        } => constr(1, [int(*chunk), bytes(sums), sum_proof(p)]),
        Refutation::GateShape {
            index,
            child,
            path: p,
            spec,
            spec_path,
        } => constr(
            2,
            [
                int(*index),
                bytes(child),
                path(p),
                bytes(spec),
                path(spec_path),
            ],
        ),
        Refutation::SegmentShape {
            index,
            child,
            path: p,
        } => constr(3, [int(*index), bytes(child), path(p)]),
        Refutation::UnusedRotation { index, leaf } => constr(4, [int(*index), opening(leaf)]),
    }
}

pub fn turn(t: &Turn) -> Data {
    let i = |n: &usize| int(*n);
    // The ninth constructor and later ones have tags of their own.
    let late = |tag: u8, fields: Vec<Data>| [vec![0xd9, 0x05, tag - 7], list(fields)].concat();
    match t {
        Turn::ShowGates => constr(0, []),
        Turn::PickGate => constr(1, []),
        Turn::ShowSegments { gate, node } => constr(2, [i(gate), bytes(node)]),
        Turn::PickSegment { gate, node } => constr(3, [i(gate), bytes(node)]),
        Turn::ShowPages {
            gate,
            segment,
            node,
        } => constr(4, [i(gate), i(segment), bytes(node)]),
        Turn::PickPage {
            gate,
            segment,
            pages,
        } => constr(5, [i(gate), i(segment), bytes(pages)]),
        Turn::ShowPage {
            gate,
            segment,
            pages,
            page,
            node,
        } => constr(6, [i(gate), i(segment), bytes(pages), i(page), bytes(node)]),
        Turn::ProveWord {
            gate,
            segment,
            pages,
            page,
        } => late(7, vec![i(gate), i(segment), bytes(pages), i(page)]),
        Turn::ShowRotations { gate, node } => late(8, vec![i(gate), bytes(node)]),
        Turn::PickRotation { gate, node } => late(9, vec![i(gate), bytes(node)]),
        Turn::ShowSums {
            gate,
            rotation,
            value,
        } => late(10, vec![i(gate), i(rotation), int(*value as usize)]),
        Turn::ProveSum {
            gate,
            rotation,
            value,
            sums,
        } => late(
            11,
            vec![i(gate), i(rotation), int(*value as usize), bytes(sums)],
        ),
    }
}

pub fn step(m: &Move) -> Data {
    match m {
        Move::Show(b) => constr(0, [bytes(b)]),
        Move::Pick {
            index,
            child,
            path: p,
        } => constr(1, [int(*index), bytes(child), path(p)]),
        Move::PickPage { index, pages } => constr(2, [int(*index), bytes(pages)]),
        Move::PickRotation { index, leaf } => constr(3, [int(*index), opening(leaf)]),
    }
}
