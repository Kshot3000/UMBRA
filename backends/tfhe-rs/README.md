# HERMES-U2: TFHE-rs backend eval harness

Standalone benchmark harness for the **TFHE-rs CUDA (GPU) backend** and its
CPU counterpart, built for the UMBRA FHE coprocessor evaluation (HERMES-U2).

These crates are intentionally **not** members of the UMBRA workspace: `tfhe`
with the `gpu` feature is a heavy dependency and must never pollute the
umbra-core build. Each crate carries its own `[workspace]` marker.

## Layout

```
backends/tfhe-rs/
  common.rs       shared bench source (single source of truth, included by both crates)
  gpu/            tfhe = { version = "1.8.2", features = ["gpu"] }  -> GPU variant
  cpu/            tfhe = { version = "1.8.2" }                      -> CPU variant (same ops)
  batch/          tfhe = { version = "1.8.2", features = ["gpu"] }  -> U2B batch / multi-stream variant
  run-gpu.sh      runner for the GPU variant (Linux host, e.g. WSL2)
  run-cpu.sh      runner for the CPU variant
  run-batch.sh    runner for the U2B batch variant (GPU batch + stream sweep, then CPU comparison)
```

## What it measures

- `fhebool_xor`   — one PBS per op (headline PBS latency)
- `fheuint8_add`  — non-PBS homomorphic add (reference)
- `fheuint8_mul`  — homomorphic mul with carry bootstrapping (secondary PBS-heavy op)
- key sizes: client key bytes, compressed server key bytes, GPU key VRAM delta
- ciphertext sizes for FheBool / FheUint8
- peak GPU memory during the timed loops (200 ms nvidia-smi sampling)
- correctness gates (decrypt-and-compare) run before any timing is reported

Every run emits one JSON record. Timing loops are adaptive: ~8 s of op time,
clamped to 50..4000 iterations; 3 untimed warmup ops first.

## Building / running

Linux only (TFHE-rs GPU backend is officially unsupported on Windows — see
the dead-end record in `docs/evidence/hermes-u2.md`).

```bash
# inside a Linux distro with CUDA toolkit + rustup:
./run-gpu.sh /path/to/out/tfhe-gpu-<ts>.json
./run-cpu.sh /path/to/out/tfhe-cpu-<ts>.json
./run-batch.sh      # U2B: FheBool XOR batch sweep (1..2048), stream sweep (1/4/8/16),
                    # resident-key check, CPU comparison — one decompress for the whole sweep
```

The record's `machine` block (GPU model, driver, toolkit, rustc, free VRAM at
run start) is collected by the runner and merged into the JSON.

## Pinning

`tfhe` is pinned to 1.8.2 in both Cargo.toml files. The exact resolved
version + checksum must be read from the crate's `Cargo.lock` after each
build and recorded in the evidence doc — do not trust the manifest alone.

## Silent Gavel GPU load test

Hermes measured a total of 2,026 MiB peak device memory during U2's
single-operation GPU runs. The next target is sustained throughput on
Silent Gavel's auction workload. Run independent auctions simultaneously
with one evaluation key resident on the selected GPU. Each worker gets a
CUDA stream and shares the resident key.
[HERMES-U2 results](../../docs/evidence/hermes-u2.md)
and [TFHE-rs GPU scheduling](https://docs.zama.org/tfhe-rs/hardware-acceleration/run-on-gpu/multi-gpu).

### Run the paired sweep

Use the dedicated RTX 3090 and the WSL2 CUDA setup from HERMES-U2. Run both
backends in the same distro and keep other GPU workloads idle. The runner
uses the GPU selected by `--gpu` (an `nvidia-smi` index or UUID) and pins
the CUDA process to that card. Use Python 3, Rust 1.91.1 or newer, and a
CUDA toolkit on the GPU side.

```bash
# From the repository root
set -o pipefail
export CUDA_MODULE_LOADING=EAGER
python3 backends/tfhe-rs/bench-silent-gavel.py gpu --gpu 0 --workers 1,2,4,8,16 --jobs 96 |
  tee silent-gavel-3090.jsonl
python3 backends/tfhe-rs/bench-silent-gavel.py cpu --workers 1,2,4 --jobs 24 |
  tee silent-gavel-cpu.jsonl
```

Both builds use their locked TFHE-rs 1.8.2 dependencies and the same explicit
group-4 PBS parameters, the GPU preset used for a controlled comparison.
Repeat the winning GPU setting with `--jobs 24` to pair it with the CPU
run. Each run generates its own disposable key and
encrypts the same synthetic fixture sequence. It checks all six edge cases
before timing, then checks every measured result against its expected
winner and price. A CUDA run checks that the output was produced on the GPU
and returns an error on failure. For a quick smoke test, use
`--workers 1,2 --jobs 6`. For sustained data, use up to 256 jobs with the same
job count at each compared worker setting.

### Compare host inputs with resident GPU inputs

Neptune Privacy's Triton prover keeps working data on the GPU and times
transfers separately. UMBRA can now measure this on the same encrypted
auction workload. After the worker sweep, compare both placements at the
same worker count and batch size. This example uses eight workers.
[Triton GPU proof context](https://github.com/neptuneprivacy/triton-vm-prover/blob/0932f8047a0914f118e35edfd5383dd024cf9b173/src/gpu/gpu_proof_context.cu).

```bash
python3 backends/tfhe-rs/bench-silent-gavel.py gpu --gpu 0 --workers 8 --jobs 96 |
  tee silent-gavel-host.jsonl
python3 backends/tfhe-rs/bench-silent-gavel.py gpu --gpu 0 --workers 8 --jobs 96 --resident-inputs |
  tee silent-gavel-resident.jsonl
```

The resident run stages the encrypted batch once in VRAM before the workers
start. It reports `input_staging_seconds`, GPU telemetry for that window,
and both evaluation throughput and throughput including staging. Use
`jobs_per_second_including_staging` for one-shot jobs. The evaluation-only
rate shows the potential when jobs can reuse ciphertexts that are already
resident, such as an encrypted order book. Both modes return the encrypted
output to the host and verify the result.

### Read the results

- **Auctions per second** covers all jobs from starting the worker threads
  through collecting the encrypted output. Host inputs transfer during the
  evaluation window. Resident inputs transfer in the staging window.
  Key setup, client encryption, final decryption, and chain or network work
  are outside that interval.
- **p50 and p95 service latency** measure the time from a worker picking up
  a job to returning its encrypted result. A deployed service also needs to
  account for queue wait.
- **GPU telemetry** samples during the timed window. VRAM is device-wide
  allocated memory. GPU and memory activity are sampled busy time. Use
  `null` for unsupported counters and increase the job count if a run
  captures too few samples. [NVIDIA counter definitions](https://nvidia.custhelp.com/app/answers/detail/a_id/3751/).

Repeat the fastest points and compare their p95 service latency. Try 32
workers if throughput is still rising at 16 and memory is available. If
throughput flattens with GPU idle gaps, capture a CUDA timeline with Nsight
Systems to distinguish host launch gaps, transfers, and PBS kernel time.
If transfers dominate, use the residency comparison to size the benefit
before prototyping batched uploads. If comparison kernels dominate,
measure the same 35-bit packed score using
TFHE-rs's 40-bit type. Use kernel profiling to distinguish memory bandwidth
limits from SM limits when the device stays busy. If a run fails, keep its
failure record and repeat the preceding successful setting. Run the same
sweep on an RTX 5090 when available before comparing the two cards.
[NVIDIA Nsight Systems](https://developer.nvidia.com/nsight-systems).

### Auction rules and Midnight integration

The fixtures mirror Silent Gavel's eight-slot result rule. The greatest
qualifying bid wins, equality meets the encrypted reserve, and ties favor
the earliest accepted slot. The worker receives fixed-size ciphertext
inputs, uses a seven-comparison tournament, and returns one encrypted
result. The result encodes the winning slot and price or a no-winner
sentinel. Only the local fixture harness holds the test decryption key.
[Silent Gavel Compact contract](https://github.com/Kshot3000/Midnight-Dapps-Sites-Research/blob/main/apps/silent-gavel/contract/silent-gavel.compact).

The benchmark runs offline with synthetic inputs. The existing Compact
contract's finalizer consumes private bid openings. A future UMBRA bridge
needs to bind the encrypted inputs to admitted on-chain slots, prove
that the amount and slot encoded in each ciphertext match its committed
bid, and specify who can decrypt the winner and what Midnight verifies
before accepting a result. Commitments bind inputs and outputs to the job.
Execution correctness requires its own verification.
