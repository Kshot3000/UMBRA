//! One encrypted auction, step by step, for the page at `docs/court`.
//!
//! The page plays everybody: the bidders, the operator who runs the auction on
//! ciphertexts and may cheat, and a watcher who ran it too. Keys are made in
//! the browser from its own randomness and never leave it.
//!
//! Calls go through plain numbers. Whatever is longer is JSON, read from
//! `text_at` and `text_len`.

use std::cell::RefCell;
use std::fmt::Write;
use umbra_court::check::{expected, Roots, Spot};
use umbra_court::circuit::Auction;
use umbra_court::court::{Refutation, Turn};
use umbra_court::gate::Evaluator;
use umbra_court::merkle::Hash;
use umbra_court::params::*;
use umbra_court::players::{dispute, Watcher, Worker};
use umbra_court::scheme::{EvalKey, PublicKey, Randomness, RingCt, SecretKey, CHUNKS};
use umbra_court::trace::{lie_about, GateTrace, Job, KeyTrees, Lie, Page, Place, Trace, PAGES};
use umbra_court::{data, gate};

pub struct Game {
    auction: Auction,
    rng: Randomness,
    secret: SecretKey,
    public: PublicKey,
    key: EvalKey,
    keys: KeyTrees,
    eval: Evaluator,
    inputs: Vec<Box<RingCt>>,
    honest: Vec<GateTrace>,
    lies: Vec<Lie>,
    claimed: Vec<GateTrace>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        write!(s, "{b:02x}").expect("a string takes anything");
        s
    })
}

impl Game {
    pub fn new(seed: [u8; 32], bidders: usize, bits: usize, floor: u32) -> Self {
        let mut rng = Randomness::from_seed(seed);
        let secret = SecretKey::generate(&mut rng);
        let public = secret.public_key(&mut rng);
        let key = secret.eval_key(&mut rng);
        Game {
            auction: Auction::new(bidders, bits, floor),
            keys: KeyTrees::new(&key),
            eval: Evaluator::new(&key),
            rng,
            secret,
            public,
            key,
            inputs: Vec::new(),
            honest: Vec::new(),
            lies: Vec::new(),
            claimed: Vec::new(),
        }
    }

    pub fn gates(&self) -> usize {
        self.auction.circuit.gates.len()
    }

    /// Seals the next bid.
    pub fn bid(&mut self, amount: u32) -> String {
        let ct = self
            .public
            .encrypt(&self.auction.bid(amount), &mut self.rng);
        let first: Vec<u8> = ct[0][..24].iter().flat_map(|w| w.to_le_bytes()).collect();
        self.inputs.push(ct);
        hex(&first)
    }

    fn job(&self) -> Job<'_> {
        Job {
            circuit: &self.auction.circuit,
            inputs: &self.inputs,
            eval: &self.eval,
            key: &self.key,
        }
    }

    /// Computes the next gate as it should be. Returns how many are done.
    pub fn compute(&mut self) -> usize {
        let job = self.job();
        let made = job.run_gate(
            &job.operands(self.honest.len(), |g| &self.honest[g].result),
            None,
        );
        self.honest.push(made);
        self.honest.len()
    }

    /// Makes the operator answer `winner` and `price`, whatever the bids are.
    pub fn rig(&mut self, winner: u32, price: u32) {
        let bits = self.auction.circuit.outputs.len() - self.auction.bits;
        let wanted = (0..bits)
            .map(|i| winner >> i & 1)
            .chain((0..self.auction.bits).map(|i| price >> i & 1));
        self.lies = self
            .auction
            .circuit
            .outputs
            .iter()
            .zip(wanted)
            .map(|(&gate, bit)| Lie {
                gate,
                place: Place::Result,
                by: if bit == 1 { MU } else { Q - MU },
            })
            .collect();
        self.claimed.clear();
    }

    /// Makes the operator change one number of page `page` of a step.
    pub fn tamper(&mut self, gate: usize, step: usize, page: usize, word: usize, by: u32) {
        let place = Place::Word { step, page, word };
        self.lies = vec![Lie { gate, place, by }];
        self.claimed.clear();
    }

    /// Computes the next gate as the cheating operator does. A gate that no
    /// lie has reached is the honest one, so it is copied.
    pub fn cheat(&mut self) -> usize {
        let g = self.claimed.len();
        let lie = lie_about(&self.lies, g);
        let reached = self.auction.circuit.gates[g]
            .refs
            .iter()
            .any(|(_, source)| match *source {
                gate::Source::Gate(from) => self.claimed[from].root != self.honest[from].root,
                gate::Source::Input { .. } => false,
            });
        let made = if lie.is_some() || reached {
            let job = self.job();
            job.run_gate(&job.operands(g, |g| &self.claimed[g].result), lie)
        } else {
            self.honest[g].clone()
        };
        self.claimed.push(made);
        self.claimed.len()
    }

    /// What the key holder reads: the winner, 0 for none, and the price.
    pub fn answer(&self, claimed: bool) -> (u32, u32) {
        let gates = if claimed { &self.claimed } else { &self.honest };
        let bit = |&g: &usize| self.secret.decrypt(&gates[g].result, 0);
        let bits: Vec<bool> = self.auction.circuit.outputs.iter().map(bit).collect();
        self.auction.read(&bits)
    }

    /// Plays the dispute and tells it as JSON.
    pub fn trial(&self) -> String {
        let job = self.job();
        let honest = Trace::new(self.honest.clone());
        let claimed = Trace::new(self.claimed.clone());
        let roots = Roots::new(&job, &self.keys, claimed.root);
        let watcher = Watcher {
            job: &job,
            keys: &self.keys,
            trace: &honest,
        };
        let worker = Worker {
            job: &job,
            trace: claimed,
            lies: self.lies.clone(),
        };
        let d = dispute(&roots, &worker, &watcher);
        let moves: Vec<String> = d
            .moves
            .iter()
            .map(|(turn, step)| {
                format!(
                    r#"{{"turn":"{}","worker":{},"bytes":{}}}"#,
                    name(turn),
                    turn.is_workers(),
                    data::step(step).len()
                )
            })
            .collect();
        let end = match &d.end {
            Some((turn, refutation)) => self.verdict(&roots, turn, refutation),
            None => "null".into(),
        };
        format!(
            r#"{{"honest":"{}","claimed":"{}","moves":[{}],"end":{end}}}"#,
            hex(&honest.root),
            hex(&roots.trace),
            moves.join(",")
        )
    }

    /// Where the lie was, what the operator wrote there and what it should be.
    fn verdict(&self, roots: &Roots, turn: &Turn, refutation: &Refutation) -> String {
        let redeemer = data::refutation(refutation);
        let place = match (turn, refutation) {
            (
                Turn::ProveWord {
                    gate,
                    segment,
                    page,
                    ..
                },
                Refutation::Word {
                    at,
                    leaf,
                    pages,
                    proof,
                },
            ) => {
                let list: Vec<Hash> = pages
                    .chunks(32)
                    .map(|c| c.try_into().expect("32 bytes"))
                    .collect();
                let spot = Spot {
                    gate: *gate,
                    segment: *segment,
                    pages: &list,
                    page: *page,
                };
                let right = expected(roots, &spot, *at, proof).expect("the proof holds");
                let first = at % (leaf.data.len() / 4) * 4;
                let wrote =
                    u32::from_le_bytes(leaf.data[first..first + 4].try_into().expect("four bytes"));
                let (kind, polynomial) = match Page::of(page % PAGES) {
                    Page::Half(n) => ("half", n),
                    Page::Product(n) => ("product", n),
                    Page::HalfBack(n) => ("half_back", n),
                    Page::Accumulator(n) => ("accumulator", n),
                };
                format!(
                    r#""gate":{gate},"segment":{segment},"step":{},"page":{page},"kind":"{kind}","polynomial":{polynomial},"word":{at},"wrote":{wrote},"right":{right}"#,
                    (segment - 1) * STRIDE + page / PAGES,
                )
            }
            _ => unreachable!("this page only plants wrong words"),
        };
        format!(
            r#"{{{place},"bytes":{},"redeemer":"{}"}}"#,
            redeemer.len(),
            hex(&redeemer)
        )
    }

    /// The size of the job, as JSON.
    pub fn facts(&self) -> String {
        let gates = self.gates();
        let numbers = gates * (SMALL_N * PAGES * N + (SMALL_N + 1) * (CHUNKS + 1));
        format!(
            r#"{{"gates":{gates},"steps":{SMALL_N},"pages":{PAGES},"words":{N},"numbers":{numbers},"key_bytes":{},"bid_bytes":{}}}"#,
            4 * (self.key.bsk.len() + self.key.ksk.len()),
            4 * POLYS * N,
        )
    }
}

fn name(turn: &Turn) -> &'static str {
    match turn {
        Turn::ShowGates => "ShowGates",
        Turn::PickGate => "PickGate",
        Turn::ShowSegments { .. } => "ShowSegments",
        Turn::PickSegment { .. } => "PickSegment",
        Turn::ShowPages { .. } => "ShowPages",
        Turn::PickPage { .. } => "PickPage",
        Turn::ShowPage { .. } => "ShowPage",
        Turn::ProveWord { .. } => "ProveWord",
        Turn::ShowRotations { .. } => "ShowRotations",
        Turn::PickRotation { .. } => "PickRotation",
        Turn::ShowSums { .. } => "ShowSums",
        Turn::ProveSum { .. } => "ProveSum",
    }
}

// ------------------------------------------------------- what the page calls

thread_local! {
    static SEED: RefCell<[u8; 32]> = const { RefCell::new([0; 32]) };
    static GAME: RefCell<Option<Game>> = const { RefCell::new(None) };
    static TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

fn with<T>(f: impl FnOnce(&mut Game) -> T) -> T {
    GAME.with_borrow_mut(|g| f(g.as_mut().expect("setup comes first")))
}

fn say(text: String) {
    TEXT.set(text);
}

/// Where the page puts 32 random bytes before `setup`.
#[no_mangle]
pub extern "C" fn seed_at() -> *mut u8 {
    SEED.with_borrow_mut(|s| s.as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn text_at() -> *const u8 {
    TEXT.with_borrow(|t| t.as_ptr())
}

#[no_mangle]
pub extern "C" fn text_len() -> usize {
    TEXT.with_borrow(|t| t.len())
}

#[no_mangle]
pub extern "C" fn setup(bidders: usize, bits: usize, floor: u32) {
    let seed = SEED.replace([0; 32]);
    let game = Game::new(seed, bidders, bits, floor);
    say(game.facts());
    GAME.set(Some(game));
}

#[no_mangle]
pub extern "C" fn bid(amount: u32) {
    say(with(|g| g.bid(amount)));
}

#[no_mangle]
pub extern "C" fn compute() -> usize {
    with(Game::compute)
}

#[no_mangle]
pub extern "C" fn rig(winner: u32, price: u32) {
    with(|g| g.rig(winner, price));
}

#[no_mangle]
pub extern "C" fn tamper(gate: usize, step: usize, page: usize, word: usize, by: u32) {
    with(|g| g.tamper(gate, step, page, word, by));
}

/// An operator that tells the truth.
#[no_mangle]
pub extern "C" fn behave() {
    with(|g| {
        g.lies.clear();
        g.claimed.clear();
    });
}

#[no_mangle]
pub extern "C" fn cheat() -> usize {
    with(Game::cheat)
}

#[no_mangle]
pub extern "C" fn answer(claimed: u32) {
    let (winner, price) = with(|g| g.answer(claimed != 0));
    say(format!(r#"{{"winner":{winner},"price":{price}}}"#));
}

#[no_mangle]
pub extern "C" fn trial() {
    say(with(|g| g.trial()));
}

/// New bids under the same keys.
#[no_mangle]
pub extern "C" fn again() {
    with(|g| {
        g.inputs.clear();
        g.honest.clear();
        g.claimed.clear();
        g.lies.clear();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "67bda05a8e63f89598b879612a8f71eb25af85a064a0f340f115827d30870b46";

    #[test]
    fn a_visitor_is_caught_and_an_honest_operator_is_not() {
        let mut g = Game::new([9; 32], 3, 3, 1);
        for amount in [4, 7, 2] {
            g.bid(amount);
        }
        while g.compute() < g.gates() {}
        assert_eq!(g.answer(false), (2, 7));

        while g.cheat() < g.gates() {}
        assert!(g.trial().ends_with(r#""end":null}"#));

        // The page's build must get the same bytes: scripts/test_court_page.mjs.
        assert!(g.trial().contains(ROOT));

        g.rig(3, 2);
        while g.cheat() < g.gates() {}
        assert_eq!(g.answer(true), (3, 2));
        assert!(g.trial().contains(r#""kind":"accumulator""#));

        g.tamper(1, 700, 9, 100, 1);
        while g.cheat() < g.gates() {}
        let t = g.trial();
        assert!(
            t.contains(r#""gate":1,"segment":88,"step":700"#),
            "{}",
            &t[..900]
        );
        assert_eq!(t.matches(r#""turn""#).count(), 7);
    }
}
