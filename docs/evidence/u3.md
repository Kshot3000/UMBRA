# U3 — Fused NTT kernel behind the NttBackend trait

Branch `claude/u3-fused-ntt`, measured tree `c430ad4`. Executor: Muse
(Hermes' hardware seat, taken over 2026-12-02 at Kyle's order).

## Machine and conditions

| Item | Value |
|---|---|
| Host | alien — Intel i9-11900KF (16 logical CPUs), 128 GB RAM, Windows 11 |
| GPU | NVIDIA GeForce RTX 3090 (sm_86), 24,576 MiB, driver 621.47; GPU 0 used |
| Environment | WSL2 distro `octanode` (Ubuntu 24.04), CUDA 13.0.88 (nvcc), rustc 1.100.1 |
| Conditions | LLM server OFF (full machine); pre-run `nvidia-smi`: GPU 0 759 MiB used (desktop), 23,568 MiB free, 2% util |
| Date | 2026-12-02 |

The U3 packet named the retired bedrrom rig; alien is its replacement
(Kyle, 2026-12-02). CPU baselines were therefore re-measured in-session
on this machine, as the packet requires — the bedrrom figures
(N=4096 mul 1,638.9 µs on an i5-9400F) are not comparable to this
machine's i9-11900KF and are not used below.

## Design note (written before the kernel; v2 deltas marked)

- **Shape.** One thread block (512 threads) computes one complete
  negacyclic product. Both spectra live in shared memory across all
  stages — the easy regime the architecture critique (§2) identifies
  for N ≤ 4096 with 32-bit coefficients; the hard regime is batch,
  which is a throughput problem (see Findings).
- **Radix.** Radix-2 Cooley–Tukey forward / Gentleman–Sande inverse,
  deliberately mirroring `umbra-core/src/ntt.rs` stage-for-stage so the
  GPU result is bit-for-bit identical to the CPU reference — the
  correctness gate below depends on that identity. Radix-4/8 and
  Stockham shapes are future work, not needed to beat the CPU curve.
- **Fusing.** Bit-reversal and the ψ twist are fused into the global→
  shared load; pointwise multiply happens in shared; bit-reversal,
  N⁻¹ scaling, and the ψ⁻¹ untwist are fused into the store.
- **Bank conflicts.** Shared arrays are padded one u32 per 32 entries
  (`phys(i) = i + (i >> 5)`), so strides that are multiples of the
  32-bank count do not serialise. N=4096 shared total: 41 KB of the
  48 KB default limit (two padded spectra + twiddle table).
- **Twiddles.** *v1* computed `powmod(wlen, j)` inside every butterfly.
  *v2 (measured fix):* each stage's table `wlen^0..wlen^(half-1)` is
  built once per stage — threads compute one entry each in parallel —
  and butterflies read the table, per the critique's prescription.
- **Modular multiplication.** *v2:* Barrett reduction
  (µ = ⌊2⁶²/q⌋; q < 2³⁰, products < 2⁶⁰, quotient never overestimated,
  ≤ 2 correction subtractions). v1's u64 `%` compiles to a long
  division sequence on sm_86 and was the other dominant cost.
- **Selection honesty.** `cuda_available()` is a real runtime probe
  (device count via the CUDA runtime). `select_backend()` follows the
  probe. Without the `cuda` cargo feature, without a device, for
  unsupported sizes, or on any CUDA error, `CudaBackend` delegates to
  the CPU reference and `name()` says so. `cuda_poly_mul()` is the
  no-silent-fallback path the gate and bench use.
- **Build gating.** The kernel compiles via `build.rs` + nvcc only
  under `--features cuda`; the default workspace build is unchanged
  and CPU-only machines/CI stay green (verified below).

## Correctness gate (passed before any timing counted)

`cargo test -p umbra-cuda --features cuda` on the measured tree:

```
test tests::selection_matches_probe ... ok
test tests::backend_matches_cpu_backend ... ok
test tests::gpu_matches_cpu_exactly_when_device_present ... ok
```

The gate asserts **bit-for-bit equality** with `CpuNtt` at every
N ∈ {1024, 2048, 4096}: three uniform-random cases per N (the
`ntt_mul_equals_naive_negacyclic` pattern) plus the small-coefficient
pattern from `ntt_mul_small_coefficients`, where a twist sign error
shows up immediately. The bench binary re-verifies equality before
timing and refuses to report numbers on a mismatch.

Full workspace, same tree, CPU-only build (`cargo test --workspace`):
23 + 3 + 1 tests pass, 0 fail — identical to the pre-U3 baseline.

## Timing (same machine, same inputs, medians of 200 reps after warmup)

| N | CPU mul (µs) | GPU kernel-only (µs) | Kernel speedup | GPU per-call (µs) | Per-call speedup |
|---:|---:|---:|---:|---:|---:|
| 1024 | 108.4 | 88.3 | **1.23×** | 595.4 | 0.18× |
| 2048 | 225.6 | 135.8 | **1.66×** | 596.9 | 0.38× |
| 4096 | 490.7 | 224.5 | **2.19×** | 703.1 | 0.70× |

- **Kernel-only**: buffers allocated and filled once, kernel launched
  back-to-back, timed with cudaEvents. The fused kernel beats the CPU
  reference at every N, and the margin grows with N.
- **Per-call**: the trait's actual contract today — three device
  allocations, two host→device copies, one launch + sync, one
  device→host copy, three frees, **per call**. That path costs a
  roughly constant ~500 µs through WSL regardless of N and swamps the
  kernel at these sizes.
- v1 kernel-only for comparison (same bench, tree `50002f1`):
  249.6 / 409.9 / 828.6 µs (0.45× / 0.59× / 0.63×) — the v2 changes
  (twiddle tables + Barrett) are worth 2.8–3.7× on the kernel itself.
- Peak VRAM: per-call device allocations total 48 KB at N=4096; no
  measurable footprint at `nvidia-smi` resolution (post-run GPU 0
  memory identical to pre-run).

## Findings

1. **The kernel is not the bottleneck; the call path is.** A single
   product per trait call, with nothing resident, cannot pay off at
   N ≤ 4096 through this seat's WSL path — the same conclusion U2/U2B
   reached from the TFHE-rs side (batching and streams are the lever;
   single-op latency is not the product metric).
2. **The fix is a resident, batched API** — device buffers and twiddle
   tables kept across calls, products submitted in batches — which is
   exactly what the U4 PBS/external-product path needs (thousands of
   products against one resident key). Residency should be designed
   there, once, for the workload that needs it, rather than bolted
   onto this trait call.
3. Until then, on this seat the CPU reference remains the right choice
   for an isolated single product, and the honest summary of U3 is:
   **kernel proven correct and faster than CPU; per-call GPU path
   measured slower, with the reason itemised above.**

## Reproduce

```
cargo test -p umbra-cuda --features cuda          # correctness gate (device)
cargo test --workspace                            # CPU-only build, same tree
cargo run --release -p umbra-cuda --features cuda --example ntt_bench
```
