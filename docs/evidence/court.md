# UMBRA Court: the measurements (2026-12-31)

What was measured, with what, and where the output is. The design and its
limits are in [`../COURT.md`](../COURT.md).

Machine: a shared 4-thread cloud VM, Intel Xeon at 2.10 GHz, Rust 1.100.1. No
GPU. Times moved by up to a third between runs.

| What | Command | Output |
|---|---|---|
| Speed, with and without the trace | `cargo run --release -p umbra-court --example bench`, three times | [`runs/court-bench-20261231.log`](runs/court-bench-20261231.log) |
| Error before each gate's decision, 24 auctions, a new key for each | `cargo run --release -p umbra-court --example noise -- 24` | [`runs/court-noise-20261231.log`](runs/court-noise-20261231.log) |
| Lattice estimates | [`runs/court-estimator.py`](runs/court-estimator.py) under SageMath, estimator at `67e4e7d` | [`runs/court-estimator-20261231.log`](runs/court-estimator-20261231.log) |
| Contract tests, 85 of 85, with their cost | `aiken check`, v1.1.24 | [`runs/court-aiken-20261231.log`](runs/court-aiken-20261231.log) |
| Whole disputes, each transaction's size, cost and fee | `node run.mjs` | [`../../contracts/cardano/emulator/results.json`](../../contracts/cardano/emulator/results.json) |

Notes:

- The estimator log also has the parameter sets that were tried and dropped.
  Dimension 768 with error 8,192 came to 2^120.3 under the quantum model, so
  the set moved to 800 and 16,384.
- Its first ternary line, dimension 1,024, is this repository's set v1. It
  gives the 2^105.1 that `quantum-resistance.md` records, which checks the
  setup.
- `court-estimator.py` expects two copies of the estimator, the second with the
  sieve exponent 0.292 changed to 0.2570. The paths are at its top.
- The emulator refused 201 transactions that were wrong on purpose: the other
  side's move, a payout short or to somebody else, the treasury left out, an
  early timeout, a proof of something else. Each had to be refused by the
  contract itself.
- The emulator is not a network. It applies Lucid's default protocol
  parameters.
