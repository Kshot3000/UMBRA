//! Hash trees. SHA-256, because Plutus and Compact both compute it.
//!
//! Every tree has a fixed depth that the verifier knows, and a leaf and a node
//! never start with the same byte, so an opening has one reading.

use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];

/// Fills the places of a tree that hold nothing.
pub const EMPTY: Hash = [0; 32];

pub fn leaf(data: &[u8]) -> Hash {
    Sha256::new()
        .chain_update([0])
        .chain_update(data)
        .finalize()
        .into()
}

pub fn node(l: &Hash, r: &Hash) -> Hash {
    let mut block = [0; 65];
    block[0] = 1;
    block[1..33].copy_from_slice(l);
    block[33..].copy_from_slice(r);
    Sha256::digest(block).into()
}

/// The root over `nodes`, whose number must be a power of two.
pub fn root(mut nodes: Vec<Hash>) -> Hash {
    assert!(nodes.len().is_power_of_two());
    while nodes.len() > 1 {
        let half = nodes.len() / 2;
        for i in 0..half {
            nodes[i] = node(&nodes[2 * i], &nodes[2 * i + 1]);
        }
        nodes.truncate(half);
    }
    nodes[0]
}

/// `nodes` with empty places up to `2^depth`.
pub fn pad(mut nodes: Vec<Hash>, depth: usize) -> Vec<Hash> {
    assert!(nodes.len() <= 1 << depth);
    nodes.resize(1 << depth, EMPTY);
    nodes
}

/// The siblings on the way from place `index` to the root, lowest first.
pub fn path(mut nodes: Vec<Hash>, mut index: usize) -> Vec<Hash> {
    assert!(nodes.len().is_power_of_two() && index < nodes.len());
    let mut out = Vec::new();
    while nodes.len() > 1 {
        out.push(nodes[index ^ 1]);
        nodes = nodes.chunks(2).map(|p| node(&p[0], &p[1])).collect();
        index /= 2;
    }
    out
}

/// The root that `hash` at `index` implies. `None` unless the path is `depth`
/// long and the index fits in it.
pub fn fold(hash: Hash, mut index: usize, path: &[Hash], depth: usize) -> Option<Hash> {
    if path.len() != depth || index >> depth != 0 {
        return None;
    }
    let mut at = hash;
    for sibling in path {
        at = if index & 1 == 0 {
            node(&at, sibling)
        } else {
            node(sibling, &at)
        };
        index >>= 1;
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_leaf_opens_at_its_place_only() {
        let nodes: Vec<Hash> = (0u8..8).map(|i| leaf(&[i])).collect();
        let top = root(nodes.clone());
        for i in 0..8 {
            let p = path(nodes.clone(), i);
            for j in 0..8 {
                assert_eq!(fold(nodes[i], j, &p, 3) == Some(top), i == j);
            }
            assert_eq!(fold(nodes[i], i + 8, &p, 3), None);
            assert_eq!(fold(nodes[i], i, &p[1..], 3), None);
        }
    }
}
