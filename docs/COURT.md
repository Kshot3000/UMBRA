# UMBRA Court

A worker computes on encrypted data and posts one hash. If any number in the
computation is wrong, anyone who ran it too can show that to a Cardano
contract, which works out that one number itself and takes the worker's bond.

**[Try to cheat it in your browser](https://umbra.kshot.tech/court/).**

Status: research prototype. It runs in Rust, in a browser and in a Cardano
emulator. It is on no network and nobody outside the project has reviewed it.
Labels below: **Measured** has a log, **Estimate** has a calculation, **Cited**
has a source, **Gap** is missing.

## Why

FHE hides the inputs from the worker. It does nothing to stop the worker from
returning a different result: a ciphertext of "bidder 3 wins" takes no key to
make. The bridge in this repository has that gap (an attestation, not a proof),
and `ARCHITECTURE_CRITIQUE.md` §5 lists the ways out. This is the second one,
optimistic re-execution, with a fraud proof small enough for one transaction.

A succinct proof of the whole computation would be better where it can be paid
for. HasteBoots proves 16 bootstraps in under a minute (**Cited**,
[USENIX Security 2026](https://www.usenix.org/conference/usenixsecurity26/presentation/liu-fengrun)).
Here an honest worker proves nothing and hashes a little, and only a dispute
costs anything. The price is a waiting period and the need for one honest
watcher. Optimistic FHE is not a new idea either: Fhenix describes it for
Ethereum rollups. We found no other contract on Cardano or Midnight that
checks a step of a bootstrap, which is not proof that there is none.

## How

**Every machine gets the same bytes.** All arithmetic is exact, modulo the
prime 998,244,353, with a number-theoretic transform and no floating point. So
two honest runs agree in every number, and a difference is always a mistake or
a lie. The AVX2 build, the plain build and the WebAssembly build give the same
root (checked in CI).

**The worker commits to all of it.** A gate is a key switch and 800 CMUX steps.
The worker hashes the accumulator after every 8 steps, 100 hashes a gate, and
one SHA-256 root covers the job. What lies between two hashes is worked out
again only if somebody asks.

**A dispute takes three rounds.** They lead from the root to one
polynomial, not one halving at a time, because a transaction can carry hundreds of hashes:

| Move | Who | Left in question, for the page's auction of 56 gates |
|---|---|---:|
| dispute | challenger | 460,949,944 numbers |
| show the root of every gate | worker | 460,949,944 |
| point at a gate | challenger | 8,231,249 |
| show its 100 parts | worker | 8,231,249 |
| point at one, 8 steps | challenger | 81,920 |
| show the 160 polynomials of those steps | worker | 81,920 |
| point at one | challenger | 512 |
| show it | worker | 512 |
| prove one number wrong | challenger | 1 |

Whoever does not answer in time loses.

**The contract checks one number.** The 512-point transform is laid out as two
passes, 16 columns of 32 and 32 rows of 16. So every number depends on at most
32 others, and the leaves hold exactly those. The contract evaluates one short
polynomial by Horner's rule, or one row of the external product, or one chunk
of the key switch. `crates/umbra-court/src/check.rs` is the reference and
`contracts/cardano/lib/umbra_court/check.ak` follows it.

**The money.** The worker's bond goes half to the challenger and half to the
Cardano treasury, so a worker that catches itself still loses half. A
challenger that runs out of moves loses its stake to the worker, and the window
starts again for others.

## Why an honest worker is safe, and a dishonest one is not

*Honest worker.* A refutation opens the numbers that one number depends on and
the contract recomputes it. If all of them are the honest ones, so is the
result, and the refutation fails. Anything else needs a second opening of the
same root, which is a SHA-256 collision. The worker also has to answer in time.

*Dishonest worker.* Its root differs from the watcher's. At each level the
watcher points at the **first** difference, so all that comes before is common
to both. Within a segment the pages are in the order they are computed. The
first wrong number therefore depends only on right ones, and the contract gets
the right value for it. Every number has one spelling: one that is not below
the modulus counts as wrong. Traces of the wrong shape (a missing gate, one too
many, a rotation nobody uses) have refutations of their own.

This is an argument, not a machine-checked proof (**Gap**).

## Numbers

All from 2026-12-31. Logs and commands: [`evidence/court.md`](evidence/court.md).

**On Cardano** (**Measured** in Lucid Evolution's emulator with the compiled
contract, limits 16,384 bytes, 14,000,000 memory and 10,000,000,000 steps):

| | Largest transaction | Most memory | Most steps | Fees in all |
|---|---:|---:|---:|---:|
| Nobody objects, 3 transactions | 920 B | 1.7% | 0.9% | 1.15 ada |
| Full dispute, 11 transactions | 9,343 B | 25.8% | 14.1% | 5.30 to 6.24 ada |
| Publishing the contract, once | 11,662 B | | | 0.67 ada |

A dispute costs the same however long the job is, up to the 256 gates it can
have now.

**Speed** (**Measured**, 4 threads of a shared cloud machine, so rough): a gate
takes about 30 to 39 ms on one thread with the trace, 3 to 10% more than
without it. An auction of four 8-bit bids is 100 gates and takes 1.6 s. In a
browser the page's 56 gates took 3.3 to 4.5 s on one thread.

**Correctness** (**Measured**): 24 auctions with fresh keys, 2,400 gates, all
right. The error before a gate's decision had a standard deviation of 12.3 or
less where 128 would flip the bit, 10.4 times as much. **Estimate**: if the
error is Gaussian, about 2^-80 for a gate.

**Security of the parameters** (**Estimate**, lattice-estimator at the commit
and cost models of `evidence/quantum-resistance.md`, cheapest attack found):

| Secret | Dimension | Error | Classical | Quantum |
|---|---:|---:|---:|---:|
| ring, ternary | 3 × 512 | 3.2 | 2^176.7 | 2^160.0 |
| small, binary | 800 | 16,384 | 2^144.1 | 2^131.6 |

These price known attacks on the two LWE problems. They are not a claim that
the prototype is safe to use. See the limits.

## Limits

- **Whoever holds the secret key can read every input.** Nothing here splits
  the key, and nothing proves that the key holder decrypts correctly. **Gap.**
- **At least one honest watcher** has to run the job within the window and get
  its transactions into blocks. Without one, a lie becomes final.
- **A dispute delays.** Someone willing to lose stake after stake can keep a
  true claim from becoming final for as long as they pay. They cannot make a
  false one final.
- **Inputs and evaluation key must be public** (8 KB for each input, 67 MB for
  the key), or nobody can check. The contract holds only their roots. It does
  not check that they can be fetched, that an input encrypts what it should, or
  that the evaluation key is well formed.
- **Circular security** is assumed, as is usual for bootstrapping. Attacks that
  use published decryptions (IND-CPA-D) are not analysed.
- **Side channels.** Key generation, encryption and decryption are not constant
  time.
- **Post-quantum only as far as it goes.** The encryption and the hashes are
  meant to be, the signatures on Cardano's transactions are not.
- **One circuit shape.** Gates over up to four encrypted bits, 256 to a job. It
  does not use this repository's CUDA code yet.
- **Midnight.** The contract is for Cardano. A Midnight job could read its
  outcome only through a bridge, or the check would have to be written as a
  Compact circuit. Neither exists.

## Run it

```sh
cargo test --release -p umbra-court          # every kind of lie, and honest runs
cargo run --release -p umbra-court --bin court-vectors -- check
(cd contracts/cardano && aiken check)        # the contract, on the same cases

# Whole disputes as transactions
(cd contracts/cardano && aiken build)
cargo run --release -p umbra-court --bin court-script > /tmp/script.json
(cd contracts/cardano/emulator && npm ci && node run.mjs /tmp/script.json)

# The page
scripts/build_court_page.sh && node scripts/test_court_page.mjs
python3 -m http.server -d docs               # then open /court/
```
