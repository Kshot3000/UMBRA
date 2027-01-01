//! What the page at docs/veil runs.
//!
//! The visitor types a secret. The page publishes its Poseidon hash, which is
//! how a Midnight contract would hold a commitment, and proves with
//! Midnight's released prover that it knows what is behind it. Two helpers do
//! the heavy steps. They live in the same WebAssembly as the prover, so the
//! page shows what they see and do, and nothing about speed.

use std::{
    cell::RefCell,
    fmt::Write,
    io,
    sync::{Arc, Mutex},
};

use ff::{FromUniformBytes, PrimeField};
use group::Group;
use midnight_circuits::{
    hash::poseidon::PoseidonChip,
    instructions::{hash::HashCPU, AssignmentInstructions, PublicInputInstructions},
};
use midnight_proofs::{
    circuit::{Layouter, Value},
    plonk::Error,
};
use midnight_zk_stdlib::{MidnightCircuit, MidnightVK, Relation, ZkStdLib, ZkStdLibArch};
use rand::{rngs::OsRng, RngCore};
use umbra_veil::{
    engine::{Cpu, Engine, Helper},
    plan::Plan,
    prove::{self, Keys, Public},
    scheme::Help,
    share::{Basis, Share},
    Fq, Srs, G1,
};

/// 1,024 rows: a small Midnight circuit, so that a phone is done in seconds.
const K: u32 = 10;
/// Field elements the secret is packed into, 31 bytes each.
const PARTS: usize = 3;
const MAX_SECRET: usize = 31 * PARTS - 1;

#[derive(Clone)]
struct Opening;

impl Relation for Opening {
    type Instance = Fq;
    type Witness = [Fq; PARTS];
    type Error = Error;

    fn format_instance(hash: &Fq) -> Result<Vec<Fq>, Error> {
        Ok(vec![*hash])
    }

    fn circuit(
        &self,
        std: &ZkStdLib,
        layouter: &mut impl Layouter<Fq>,
        _: Value<Fq>,
        secret: Value<[Fq; PARTS]>,
    ) -> Result<(), Error> {
        let secret = std.assign_many(layouter, &secret.transpose_array())?;
        let hash = std.poseidon(layouter, &secret)?;
        std.constrain_as_public_input(layouter, &hash)
    }

    fn used_chips(&self) -> ZkStdLibArch {
        ZkStdLibArch {
            poseidon: true,
            ..Default::default()
        }
    }

    fn write_relation<W: io::Write>(&self, _: &mut W) -> io::Result<()> {
        Ok(())
    }

    fn read_relation<R: io::Read>(_: &mut R) -> io::Result<Self> {
        Ok(Opening)
    }
}

/// How a helper behaves.
#[derive(Clone, Copy, PartialEq)]
pub enum Conduct {
    Honest,
    /// Gets one answer wrong, by the smallest amount there is.
    Lies(usize),
    /// Stops answering after some requests.
    Leaves(usize),
}

struct Watched {
    engine: Cpu,
    conduct: Conduct,
    seen: Mutex<Vec<Share>>,
}

impl Helper for Watched {
    fn commit(&self, basis: Basis, n: usize, share: &Share) -> io::Result<G1> {
        let mut seen = self.seen.lock().expect("one thread");
        let i = seen.len();
        if matches!(self.conduct, Conduct::Leaves(at) if i >= at) {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        seen.push(share.clone());
        let truth = self.engine.msm(basis, &share.expand(n))?;
        Ok(if self.conduct == Conduct::Lies(i) {
            truth + G1::generator()
        } else {
            truth
        })
    }
}

pub struct Game {
    srs: Arc<Srs>,
    vk: MidnightVK,
    keys: Keys,
    plan: Plan,
}

/// What one round looked like from everywhere.
pub struct Round {
    pub hash: Fq,
    /// The proof and whether Midnight's own verifier accepts it, or the
    /// helpers that were caught.
    pub outcome: Result<(Vec<u8>, bool), Vec<usize>>,
    pub seeds: Vec<[u8; 32]>,
    pub numbers: Vec<u8>,
    pub fallbacks: usize,
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    pub fn new() -> Self {
        // Made here and thrown away with the page. On Midnight the points come
        // from a public ceremony, and the plan from whoever wrote the contract.
        let srs = Arc::new(Srs::unsafe_setup(K, OsRng));
        let vk = midnight_zk_stdlib::setup_vk(&srs, &Opening);
        let pk = midnight_zk_stdlib::setup_pk(&Opening, &vk);
        let arch = (Opening.used_chips(), K as u8);
        let keys = Keys::adopt::<MidnightCircuit<Opening>>(pk.pk(), arch).expect("the same key");
        let mut game = Game {
            srs,
            vk,
            keys,
            plan: Plan::default(),
        };
        game.plan = game
            .with(pack(b"a sample, not the secret"), |circuit, public| {
                prove::plan(&game.srs, &game.keys, circuit, public, OsRng)
            })
            .expect("the sample is a valid witness");
        game
    }

    fn with<T>(
        &self,
        secret: [Fq; PARTS],
        f: impl FnOnce(MidnightCircuit<Opening>, &Public) -> T,
    ) -> T {
        let hash = hash(&secret);
        let circuit =
            MidnightCircuit::new(&Opening, Value::known(hash), Value::known(secret), Some(K));
        f(
            circuit,
            &Public {
                committed: &[G1::identity()],
                columns: &[&[], &[hash]],
            },
        )
    }

    pub fn handed_out(&self) -> usize {
        self.plan.delegated().count()
    }

    pub fn play(&self, secret: &[u8], conduct: [Conduct; 2]) -> Round {
        let secret = pack(secret);
        let helpers = conduct.map(|conduct| {
            let engine = Cpu::new(self.srs.clone());
            Arc::new(Watched {
                engine,
                conduct,
                seen: Mutex::default(),
            })
        });
        let help = Help::Two(helpers[0].clone(), helpers[1].clone());
        let made = self.with(secret, |circuit, public| {
            prove::prove(
                &self.srs, &self.keys, circuit, public, &self.plan, help, OsRng,
            )
        });
        let hash = hash(&secret);
        let mut fallbacks = 0;
        let outcome = match made {
            Ok((proof, report)) => {
                fallbacks = report.fallbacks;
                let accepted = midnight_zk_stdlib::verify::<Opening, blake2b_simd::State>(
                    &self.srs.verifier_params(),
                    &self.vk,
                    &hash,
                    None,
                    &proof,
                )
                .is_ok();
                Ok((proof, accepted))
            }
            Err(prove::Error::BadHelpers(who)) => Err(who),
            Err(e) => panic!("{e}"),
        };
        let (mut seeds, mut numbers) = (vec![], vec![]);
        for helper in &helpers {
            for share in helper.seen.lock().expect("one thread").iter() {
                match share {
                    Share::Seed(seed) => seeds.push(*seed),
                    Share::Masked(v) => v
                        .iter()
                        .for_each(|x| numbers.extend_from_slice(x.to_repr().as_ref())),
                }
            }
        }
        Round {
            hash,
            outcome,
            seeds,
            numbers,
            fallbacks,
        }
    }
}

fn hash(secret: &[Fq; PARTS]) -> Fq {
    <PoseidonChip<Fq> as HashCPU<Fq, Fq>>::hash(secret)
}

/// The text with its length in front, 31 bytes to an element.
fn pack(text: &[u8]) -> [Fq; PARTS] {
    let text = &text[..text.len().min(MAX_SECRET)];
    let mut bytes = [0u8; 31 * PARTS];
    bytes[0] = text.len() as u8;
    bytes[1..=text.len()].copy_from_slice(text);
    std::array::from_fn(|i| {
        let mut wide = [0u8; 64];
        wide[..31].copy_from_slice(&bytes[31 * i..31 * (i + 1)]);
        Fq::from_uniform_bytes(&wide)
    })
}

// --- The page's side. One thread, one game. ---

#[derive(Default)]
struct Page {
    game: Option<Game>,
    input: Vec<u8>,
    text: String,
    numbers: Vec<u8>,
}

thread_local!(static PAGE: RefCell<Page> = RefCell::default());

fn page<T>(f: impl FnOnce(&mut Page) -> T) -> T {
    PAGE.with(|p| f(&mut p.borrow_mut()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Makes the keys. Leaves `{rows, handed_out}`.
#[no_mangle]
pub extern "C" fn setup() {
    page(|p| {
        let game = Game::new();
        p.text = format!(
            "{{\"rows\":{},\"handed_out\":{}}}",
            1 << K,
            game.handed_out()
        );
        p.game = Some(game);
    })
}

/// Room for the secret, as UTF-8.
#[no_mangle]
pub extern "C" fn input_at(len: usize) -> *mut u8 {
    page(|p| {
        p.input = vec![0; len];
        p.input.as_mut_ptr()
    })
}

/// 0: both honest. 1 or 2: that helper lies once. 3: the second one leaves.
#[no_mangle]
pub extern "C" fn play(mode: u32) {
    page(|p| {
        let game = p.game.as_ref().expect("setup comes first");
        let some = OsRng.next_u32() as usize % game.handed_out();
        let conduct = match mode {
            1 => [Conduct::Lies(some), Conduct::Honest],
            2 => [Conduct::Honest, Conduct::Lies(some)],
            3 => [Conduct::Honest, Conduct::Leaves(game.handed_out() / 2)],
            _ => [Conduct::Honest; 2],
        };
        let r = game.play(&p.input, conduct);
        let (proof, accepted, caught) = match &r.outcome {
            Ok((proof, accepted)) => (hex(proof), *accepted, vec![]),
            Err(who) => (String::new(), false, who.iter().map(|i| i + 1).collect()),
        };
        let seeds: Vec<String> = r.seeds.iter().map(|s| format!("\"{}\"", hex(s))).collect();
        let hash: Vec<u8> = r.hash.to_repr().as_ref().iter().rev().copied().collect();
        p.text = format!(
            "{{\"hash\":\"{}\",\"proof\":\"{proof}\",\"accepted\":{accepted},\"caught\":{caught:?},\"fallbacks\":{},\"lie\":{},\"seeds\":[{}]}}",
            hex(&hash),
            r.fallbacks,
            some + 1,
            seeds.join(","),
        );
        p.numbers = r.numbers;
    })
}

#[no_mangle]
pub extern "C" fn text_at() -> *const u8 {
    page(|p| p.text.as_ptr())
}

#[no_mangle]
pub extern "C" fn text_len() -> usize {
    page(|p| p.text.len())
}

/// Everything the second helper received.
#[no_mangle]
pub extern "C" fn numbers_at() -> *const u8 {
    page(|p| p.numbers.as_ptr())
}

#[no_mangle]
pub extern "C" fn numbers_len() -> usize {
    page(|p| p.numbers.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_on_the_page() {
        let game = Game::new();
        let h = game.handed_out();
        assert!(h >= 5, "{h} handed out");
        let secret = b"launch code 0451";

        let r = game.play(secret, [Conduct::Honest; 2]);
        assert!(matches!(r.outcome, Ok((_, true))));
        assert_eq!((r.seeds.len(), r.numbers.len()), (h, h << K << 5));
        assert!(!r.numbers.windows(4).any(|w| w == b"0451"));

        for i in [0, h - 1] {
            let r = game.play(secret, [Conduct::Lies(i), Conduct::Honest]);
            assert_eq!(r.outcome.unwrap_err(), [0]);
            let r = game.play(secret, [Conduct::Honest, Conduct::Lies(i)]);
            assert_eq!(r.outcome.unwrap_err(), [1]);
        }

        let r = game.play(secret, [Conduct::Honest, Conduct::Leaves(h / 2)]);
        assert!(matches!(r.outcome, Ok((_, true))));
        assert_eq!(r.fallbacks, h - h / 2);
    }

    #[test]
    fn secrets_of_any_length_pack_differently() {
        assert_ne!(pack(b""), pack(b"\0"));
        assert_ne!(pack(b"a"), pack(b"a\0"));
        pack(&[0xff; 500]);
    }
}
