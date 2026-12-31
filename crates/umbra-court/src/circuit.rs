//! Circuits, and the sealed-bid auction as one.

use crate::gate::{Gate, Source};
use crate::merkle::{self, Hash};
use crate::params::{GATE_DEPTH, MAX_GATES, MAX_REFS};

/// Bytes that describe one gate in the circuit's tree.
pub const GATE_BYTES: usize = 1 + 6 * MAX_REFS;

impl Gate {
    /// The constant, then for each source its weight, its kind (1 input, 2
    /// gate), its number and its coefficient. Signed numbers are 8 too high.
    pub fn encode(&self) -> [u8; GATE_BYTES] {
        assert!(self.refs.len() <= MAX_REFS);
        let mut out = [0; GATE_BYTES];
        out[0] = (self.constant + 8) as u8;
        for (n, &(weight, source)) in self.refs.iter().enumerate() {
            let (kind, number, bit) = match source {
                Source::Input { ct, bit } => (1, ct, bit),
                Source::Gate(g) => (2, g, 0),
            };
            let to = &mut out[1 + 6 * n..7 + 6 * n];
            to[0] = (weight + 8) as u8;
            to[1] = kind;
            to[2..4].copy_from_slice(&(number as u16).to_le_bytes());
            to[4..6].copy_from_slice(&(bit as u16).to_le_bytes());
        }
        out
    }
}

/// A list of gates, each reading inputs and earlier gates.
#[derive(Clone, Debug)]
pub struct Circuit {
    pub gates: Vec<Gate>,
    /// The gates whose results are the answer.
    pub outputs: Vec<usize>,
}

impl Circuit {
    pub fn leaves(&self) -> Vec<Hash> {
        let hashes = self.gates.iter().map(|g| merkle::leaf(&g.encode()));
        merkle::pad(hashes.collect(), GATE_DEPTH)
    }

    /// What the circuit computes, on plain bits.
    pub fn run_plain(&self, inputs: &[Vec<bool>]) -> Vec<bool> {
        let mut values: Vec<bool> = Vec::new();
        for gate in &self.gates {
            let sum = gate.refs.iter().fold(gate.constant, |acc, &(w, source)| {
                let bit = match source {
                    Source::Input { ct, bit } => inputs[ct][bit],
                    Source::Gate(g) => values[g],
                };
                acc + if bit { w } else { -w }
            });
            assert!(sum % 2 != 0, "a gate's sum must not be able to be zero");
            values.push(sum > 0);
        }
        self.outputs.iter().map(|&g| values[g]).collect()
    }

    /// Gates grouped so that each group needs only the ones before it.
    pub fn layers(&self) -> Vec<Vec<usize>> {
        let mut level = vec![0; self.gates.len()];
        let mut layers: Vec<Vec<usize>> = Vec::new();
        for (g, gate) in self.gates.iter().enumerate() {
            for (_, source) in &gate.refs {
                if let Source::Gate(from) = *source {
                    assert!(from < g, "gate {g} reads a later one");
                    level[g] = level[g].max(level[from] + 1);
                }
            }
            if layers.len() <= level[g] {
                layers.resize(level[g] + 1, Vec::new());
            }
            layers[level[g]].push(g);
        }
        layers
    }
}

/// A bit inside a circuit under construction: a sum that is exactly `+1` or
/// `-1`, in units of `MU`. Without sources it is known to everyone.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bit {
    constant: i8,
    refs: Vec<(i8, Source)>,
}

impl Bit {
    fn known(value: bool) -> Self {
        Bit {
            constant: if value { 1 } else { -1 },
            refs: Vec::new(),
        }
    }

    fn of(source: Source) -> Self {
        Bit {
            constant: 0,
            refs: vec![(1, source)],
        }
    }

    fn value(&self) -> Option<bool> {
        self.refs.is_empty().then_some(self.constant > 0)
    }

    fn not(&self) -> Self {
        Bit {
            constant: -self.constant,
            refs: self.refs.iter().map(|&(w, s)| (-w, s)).collect(),
        }
    }
}

#[derive(Default)]
struct Builder {
    gates: Vec<Gate>,
}

impl Builder {
    fn sign(&mut self, constant: i8, bits: &[&Bit]) -> Bit {
        let gate = Gate {
            constant: constant + bits.iter().map(|b| b.constant).sum::<i8>(),
            refs: bits.iter().flat_map(|b| b.refs.clone()).collect(),
        };
        assert!(gate.refs.len() <= MAX_REFS, "a gate reads {MAX_REFS} bits");
        self.gates.push(gate);
        assert!(self.gates.len() <= MAX_GATES, "a job has {MAX_GATES} gates");
        Bit::of(Source::Gate(self.gates.len() - 1))
    }

    fn and(&mut self, a: &Bit, b: &Bit) -> Bit {
        match (a.value(), b.value()) {
            (Some(false), _) | (_, Some(false)) => Bit::known(false),
            (Some(true), _) => b.clone(),
            (_, Some(true)) => a.clone(),
            _ => self.sign(-1, &[a, b]),
        }
    }

    fn or(&mut self, a: &Bit, b: &Bit) -> Bit {
        match (a.value(), b.value()) {
            (Some(true), _) | (_, Some(true)) => Bit::known(true),
            (Some(false), _) => b.clone(),
            (_, Some(false)) => a.clone(),
            _ => self.sign(1, &[a, b]),
        }
    }

    /// Whether at least two of three are true.
    fn majority(&mut self, a: &Bit, b: &Bit, c: &Bit) -> Bit {
        for (x, y, z) in [(a, b, c), (b, a, c), (c, a, b)] {
            match x.value() {
                Some(true) => return self.or(y, z),
                Some(false) => return self.and(y, z),
                None => {}
            }
        }
        self.sign(0, &[a, b, c])
    }

    /// `if s { a } else { b }`. At most one of the two products is true, so
    /// their sum needs no gate of its own.
    fn choose(&mut self, s: &Bit, a: &Bit, b: &Bit) -> Bit {
        if a == b {
            return a.clone();
        }
        match (a.value(), b.value()) {
            (Some(true), _) => self.or(s, b),
            (Some(false), _) => self.and(&s.not(), b),
            (_, Some(true)) => self.or(&s.not(), a),
            (_, Some(false)) => self.and(s, a),
            _ => {
                let x = self.and(s, a);
                let y = self.and(&s.not(), b);
                Bit {
                    constant: x.constant + y.constant + 1,
                    refs: [x.refs, y.refs].concat(),
                }
            }
        }
    }

    /// The gate that holds `bit`, so that it can be an output.
    fn settle(&mut self, bit: &Bit) -> usize {
        if let (0, [(1, Source::Gate(g))]) = (bit.constant, bit.refs.as_slice()) {
            return *g;
        }
        self.sign(0, &[bit]);
        self.gates.len() - 1
    }
}

/// A first-price auction with a public reserve.
///
/// Input `i` holds bidder `i + 1`'s bid, lowest bit first. The answer is the
/// winner's number, 0 if nobody bid more than `floor`, and then the price,
/// both lowest bit first. The earliest of equal bids wins.
#[derive(Clone, Debug)]
pub struct Auction {
    pub bidders: usize,
    pub bits: usize,
    pub floor: u32,
    pub circuit: Circuit,
}

impl Auction {
    pub fn new(bidders: usize, bits: usize, floor: u32) -> Self {
        assert!(bidders > 0 && bits > 0 && bits < 32 && floor >> bits == 0);
        let mut b = Builder::default();
        let known = |x: u32, n: usize| (0..n).map(|i| Bit::known(x >> i & 1 == 1)).collect();
        let index_bits = Self::index_bits(bidders);
        let mut best: Vec<Bit> = known(floor, bits);
        let mut winner: Vec<Bit> = known(0, index_bits);
        for ct in 0..bidders {
            let bid: Vec<Bit> = (0..bits)
                .map(|bit| Bit::of(Source::Input { ct, bit }))
                .collect();
            // Lowest bit first: a difference higher up overrules what is
            // below it, and equal bits pass it on.
            let mut higher = Bit::known(false);
            for (x, y) in bid.iter().zip(&best) {
                higher = b.majority(x, &y.not(), &higher);
            }
            let number: Vec<Bit> = known(ct as u32 + 1, index_bits);
            for (to, from) in best.iter_mut().zip(&bid) {
                *to = b.choose(&higher, from, to);
            }
            for (to, from) in winner.iter_mut().zip(&number) {
                *to = b.choose(&higher, from, to);
            }
        }
        let outputs = winner.iter().chain(&best).map(|x| b.settle(x)).collect();
        Auction {
            bidders,
            bits,
            floor,
            circuit: Circuit {
                gates: b.gates,
                outputs,
            },
        }
    }

    fn index_bits(bidders: usize) -> usize {
        (usize::BITS - bidders.leading_zeros()) as usize
    }

    pub fn bid(&self, amount: u32) -> Vec<bool> {
        assert!(amount >> self.bits == 0, "the bid needs more bits");
        (0..self.bits).map(|i| amount >> i & 1 == 1).collect()
    }

    /// Winner (0 for none) and price from the answer's bits.
    pub fn read(&self, answer: &[bool]) -> (u32, u32) {
        let number = |bits: &[bool]| {
            bits.iter()
                .rev()
                .fold(0, |acc, &b| acc * 2 + u32::from(b))
        };
        let (winner, price) = answer.split_at(Self::index_bits(self.bidders));
        (number(winner), number(price))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_circuit_is_an_auction() {
        // Every pair of 3-bit bids at every reserve, then some larger ones.
        for floor in 0..8 {
            let a = Auction::new(2, 3, floor);
            for x in 0..8 {
                for y in 0..8 {
                    check(&a, &[x, y]);
                }
            }
        }
        let a = Auction::new(8, 8, 60);
        println!("8 bids of 8 bits: {} gates", a.circuit.gates.len());
        let a4 = Auction::new(4, 8, 0);
        println!("4 bids of 8 bits: {} gates", a4.circuit.gates.len());
        println!("layers {}", a4.circuit.layers().len());
        let mut x = 7u32;
        for _ in 0..500 {
            let bids: Vec<u32> = (0..8)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    x >> 16 & 255
                })
                .collect();
            check(&a, &bids);
        }
        check(&a, &[255; 8]);
        check(&a, &[60; 8]);
    }

    fn check(a: &Auction, bids: &[u32]) {
        let mut want = (0, a.floor);
        for (i, &bid) in bids.iter().enumerate() {
            if bid > want.1 {
                want = (i as u32 + 1, bid);
            }
        }
        let inputs: Vec<_> = bids.iter().map(|&b| a.bid(b)).collect();
        assert_eq!(a.read(&a.circuit.run_plain(&inputs)), want, "{bids:?}");
    }
}
