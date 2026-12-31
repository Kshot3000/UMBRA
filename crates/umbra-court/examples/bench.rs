//! What a gate costs, with and without the commitment that makes it
//! disputable.
//!
//! ```sh
//! cargo run --release -p umbra-court --example bench
//! ```

use std::hint::black_box;
use std::time::{Duration, Instant};
use umbra_court::circuit::Auction;
use umbra_court::gate::{first_accumulator, Evaluator};
use umbra_court::params::SEGMENTS;
use umbra_court::scheme::{Randomness, SecretKey};
use umbra_court::trace::{ct_root, Job, KeyTrees};

fn median(runs: usize, mut f: impl FnMut()) -> Duration {
    let mut times: Vec<_> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    times.sort();
    times[runs / 2]
}

fn main() {
    let mut rng = Randomness::from_seed([1; 32]);
    let secret = SecretKey::generate(&mut rng);
    let public = secret.public_key(&mut rng);
    let t = Instant::now();
    let key = secret.eval_key(&mut rng);
    println!(
        "evaluation key        {:?}, {} MB",
        t.elapsed(),
        (key.bsk.len() + key.ksk.len()) * 4 / 1_000_000
    );
    let eval = Evaluator::new(&key);
    println!(
        "encrypt a bid         {:?}",
        median(21, || drop(black_box(public.encrypt(&[true; 8], &mut rng))))
    );

    let auction = Auction::new(4, 8, 0);
    let inputs: Vec<_> = [76, 92, 54, 85]
        .map(|b| public.encrypt(&auction.bid(b), &mut rng))
        .into();
    let job = Job {
        circuit: &auction.circuit,
        inputs: &inputs,
        eval: &eval,
        key: &key,
    };
    let gate = job.operands(0, |_| unreachable!("the first gate reads inputs"));
    let rotations = eval.rotations(&gate);
    println!(
        "key switch            {:?}",
        median(41, || drop(black_box(eval.rotations(&gate))))
    );
    println!(
        "gate                  {:?}",
        median(41, || drop(black_box(eval.run(&gate))))
    );
    println!(
        "gate with its trace   {:?}",
        median(41, || drop(black_box(job.run_gate(&gate, None))))
    );
    let mut acc = first_accumulator(0);
    println!(
        "segment of 8 steps    {:?}",
        median(301, || eval.segment(&mut acc, &rotations, 0))
    );
    println!(
        "hash one accumulator  {:?}",
        median(301, || {
            black_box(ct_root(&acc));
        })
    );
    println!("hashes to a gate      {SEGMENTS}");
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    println!(
        "auction, {} gates    {:?} on {threads} threads",
        auction.circuit.gates.len(),
        median(5, || drop(black_box(job.run(threads, &[], &|_| {}))))
    );
    println!(
        "key trees, once       {:?}",
        median(1, || drop(black_box(KeyTrees::new(&key))))
    );
}
