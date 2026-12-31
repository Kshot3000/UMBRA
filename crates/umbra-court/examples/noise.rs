//! How close gates come to a wrong bit: auctions over random bids, and how far
//! each gate's rotations are from where they should be.
//!
//! ```sh
//! cargo run --release -p umbra-court --example noise -- 24
//! ```

use umbra_court::circuit::Auction;
use umbra_court::gate::Evaluator;
use umbra_court::params::*;
use umbra_court::scheme::{Randomness, SecretKey};
use umbra_court::trace::Job;

fn main() {
    let runs: u32 = std::env::args()
        .nth(1)
        .map_or(4, |a| a.parse().expect("a number of auctions"));
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let auction = Auction::new(4, 8, 0);
    // By how many ciphertexts the gate reads.
    let mut drifts: Vec<Vec<i64>> = vec![Vec::new(); MAX_REFS + 1];
    let mut worst_output = 0f64;
    let mut x = 1u32;
    for run in 0..runs {
        // A new key each time: part of the noise is fixed by the key.
        let mut rng = Randomness::from_seed([run as u8; 32]);
        let secret = SecretKey::generate(&mut rng);
        let public = secret.public_key(&mut rng);
        let key = secret.eval_key(&mut rng);
        let eval = Evaluator::new(&key);
        let bids: Vec<u32> = (0..4)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                x >> 16 & 255
            })
            .collect();
        let inputs: Vec<_> = bids
            .iter()
            .map(|&b| public.encrypt(&auction.bid(b), &mut rng))
            .collect();
        let job = Job {
            circuit: &auction.circuit,
            inputs: &inputs,
            eval: &eval,
            key: &key,
        };
        let trace = job.run(threads, &[], &|_| {});
        for (gate, made) in auction.circuit.gates.iter().zip(&trace.gates) {
            drifts[gate.refs.len()].push(secret.drift(&made.rotations));
            worst_output = worst_output.max(secret.noise(&made.result, 0));
        }
        let answer: Vec<bool> = trace
            .outputs(&auction.circuit)
            .iter()
            .map(|ct| secret.decrypt(ct, 0))
            .collect();
        let price = *bids.iter().max().expect("four bids");
        let winner = bids.iter().position(|&b| b == price).expect("somebody won") as u32 + 1;
        let want = if price == 0 { (0, 0) } else { (winner, price) };
        assert_eq!(auction.read(&answer), want, "bids {bids:?}");
    }
    println!(
        "{runs} auctions, every answer right; a gate is wrong at a drift of {}",
        N / 4
    );
    for (refs, d) in drifts.iter().enumerate().filter(|(_, d)| !d.is_empty()) {
        let count = d.len() as f64;
        let std = (d.iter().map(|&x| (x * x) as f64).sum::<f64>() / count).sqrt();
        let max = d.iter().map(|x| x.abs()).max().expect("some gates");
        println!(
            "gates that read {refs}: {count} of them, drift {std:.2} typical, {max} at most, margin {:.1} times the typical",
            N as f64 / 4.0 / std
        );
    }
    println!(
        "output noise at most {:.4} of what would flip a bit",
        worst_output
    );
}
