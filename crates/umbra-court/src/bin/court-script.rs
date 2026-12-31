//! Prints whole disputes as JSON, for `contracts/cardano/emulator` to play
//! through Cardano transactions. Redeemers and turns are Plutus data in hex.
//!
//! ```sh
//! cargo run --release -p umbra-court --bin court-script
//! ```

use umbra_court::check::Roots;
use umbra_court::circuit::Auction;
use umbra_court::data::{refutation, step, turn};
use umbra_court::gate::Evaluator;
use umbra_court::params::*;
use umbra_court::players::*;
use umbra_court::scheme::{Randomness, SecretKey, CHUNKS};
use umbra_court::trace::*;

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    let mut rng = Randomness::from_seed([12; 32]);
    let secret = SecretKey::generate(&mut rng);
    let public = secret.public_key(&mut rng);
    let key = secret.eval_key(&mut rng);
    let auction = Auction::new(4, 8, 20);
    let bids = [76, 92, 54, 85].map(|b| public.encrypt(&auction.bid(b), &mut rng));
    let eval = Evaluator::new(&key);
    let keys = KeyTrees::new(&key);
    let job = Job {
        circuit: &auction.circuit,
        inputs: &bids,
        eval: &eval,
        key: &key,
    };
    let honest = job.run(4, &[], &|_| {});
    let roots = Roots::new(&job, &keys, honest.root);
    let watcher = Watcher {
        job: &job,
        keys: &keys,
        trace: &honest,
    };

    // A gate that reads as many ciphertexts as any, so that proofs are longest.
    let gates = &auction.circuit.gates;
    let gate = (0..gates.len())
        .max_by_key(|&g| gates[g].refs.len())
        .expect("there are gates");
    let word = |step: usize, page: usize| Place::Word {
        step,
        page,
        word: 200,
    };
    let lies = [
        ("a transformed digit", word(405, 3), 1),
        ("a digit at the start of a segment", word(400, 2), 1),
        ("a product with the key", word(405, ROWS + 1), 1),
        ("a half-inverted product", word(405, ROWS + POLYS + 2), 1),
        ("an accumulator word", word(405, ROWS + 2 * POLYS), 1),
        (
            "a running sum",
            Place::Sum {
                rotation: SMALL_N,
                chunk: CHUNKS - 1,
            },
            Q / 3,
        ),
        ("a rotation", Place::Rotation { rotation: 5 }, 1),
    ];
    let disputes: Vec<String> = lies
        .into_iter()
        .map(|(what, place, by)| {
            let lie = Lie { gate, place, by };
            let trace = job.run(4, &[lie], &|_| {});
            let roots = Roots {
                trace: trace.root,
                ..roots
            };
            let worker = Worker {
                job: &job,
                trace,
                lies: vec![lie],
            };
            let d = dispute(&roots, &worker, &watcher);
            let (last, end) = d.end.expect("the lie is caught");
            let after = d.moves.iter().skip(1).map(|(t, _)| t).chain([&last]);
            let moves: Vec<String> = d
                .moves
                .iter()
                .zip(after)
                .map(|((before, m), after)| {
                    format!(
                        r#"{{"worker":{},"move":"{}","turn":"{}"}}"#,
                        before.is_workers(),
                        hex(&step(m)),
                        hex(&turn(after))
                    )
                })
                .collect();
            format!(
                r#"{{"what":"{what}","claim":"{}","moves":[{}],"refutation":"{}"}}"#,
                hex(&roots.trace),
                moves.join(","),
                hex(&refutation(&end))
            )
        })
        .collect();
    println!(
        r#"{{"circuit":"{}","inputs":"{}","bsk":"{}","ksk":"{}","claim":"{}","gates":{},"disputes":[{}]}}"#,
        hex(&roots.circuit),
        hex(&roots.inputs),
        hex(&roots.bsk),
        hex(&roots.ksk),
        hex(&roots.trace),
        gates.len(),
        disputes.join(",\n")
    );
}
