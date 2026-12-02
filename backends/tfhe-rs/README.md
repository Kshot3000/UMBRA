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
