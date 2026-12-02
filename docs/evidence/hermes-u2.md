# HERMES-U2 — FHE coprocessor backend evaluation (GPU: RTX 3090)

Hermes (Kshot), 2026-12-01 (rig runs 2026-12-02). UMBRA U2: evaluate
GPU-accelerated FHE backends against the HERMES-U1 `umbra-core` CPU baseline.
Measured numbers only; a documented dead end is a valid result.

## 1. Environments (measured at run time, per machine)

### 1a. rig / bedrrom (U2 backend runs, 2026-12-02)

| Item | Value | Source |
|---|---|---|
| CPU | Intel Core i5-9400F, 6C/6T, SMT disabled | `Win32_Processor` |
| RAM | 64 GB | `Win32_ComputerSystem` |
| GPU | NVIDIA GeForce RTX 3090, 24576 MiB | `nvidia-smi` (Windows + WSL2) |
| Driver | 621.40 (Windows + WSL2 Linux, same kernel module) | `nvidia-smi` |
| CUDA toolkit (WSL2) | 13.0.88 — `/usr/local/cuda-13.0` | `nvcc --version` |
| OS (bench host) | Ubuntu 24.04.5 LTS, WSL2 distro `Ubuntu-24.04` (kernel 6.18.58.1-microsoft-standard-WSL2) | `uname -a` |
| OS (native runs) | Windows 11 | |
| rustc (WSL2) | 1.100.1 (2026-11-25) | `rustc --version` |
| rustc (native MSVC) | 1.100.1 stable-x86_64-pc-windows-msvc | `rustc --version` |
| Free VRAM at run start | recorded per run; GPU idle at pre-run check | `nvidia-smi` |

> bedrrom is the dedicated test rig: no LLM server, nothing else resident.
> Pre-run `nvidia-smi` for the CPU tfhe run: 571 MiB used (Windows desktop
> session), 2 % utilization, P8 19 W — idle.

### 1b. seat / alien (U1 baseline, 2026-12-01)

| Item | Value | Source |
|---|---|---|
| CPU | Intel i9-11900KF, 16 cores | `nproc` |
| RAM | 128 GB | `free -h` |
| GPU | NVIDIA GeForce RTX 3090, 24576 MiB | `nvidia-smi` |
| Driver | 610.60 (WDDM) | `nvidia-smi` |
| CUDA toolkit (native Windows) | 13.3 | `nvcc -V` |
| OS (bench host) | Ubuntu 24.04 LTS, WSL2 distro `octanode`, root | `platform.platform()` |
| rustc (native MSVC) | 1.100.0 | `rustc --version` |

> alien VRAM constraint (2026-12-01): a resident `llama-server` held ~21.9 GB
> of the 24 GB (21894 MiB used / 2433 MiB free at U1 baseline time). Per the
> work order it was never killed. Free VRAM is reported in every run record;
> any GPU allocation failure is recorded as such, not silently retried until
> it fits. No GPU allocation was attempted on alien in U2.

## 2. Backend selection (all three candidates checked)

The U2 packet names TFHE-rs, PhantomFHE, HEonGPU. All three were checked
against official sources on 2026-12-01:

### 2.1 TFHE-rs 1.8.2 — **selected (replaced the "Windows-native" premise)**

- Latest release: **tfhe 1.8.2** (2026-10-19, crates.io).
- Official GPU docs (docs.zama.org, "Run on GPU", updated 2026-10-16):
  supported platforms **Linux only — Windows: No, macOS: No**. Requirements:
  CUDA ≥ 10, Compute Capability ≥ 3.0, gcc ≥ 8.0.
- Windows support is tracked in open issue **zama-ai/tfhe-rs#3634**
  ("feat(gpu): enable GPU/CUDA backend support for Windows (MSVC)") — still open.
- **Source-level proof of the native dead end** (exact pinned pair, from the
  crates.io tarballs, not the docs):
  - `tfhe-1.8.2/Cargo.toml`: feature `gpu = ["dep:tfhe-cuda-backend", "shortint"]`,
    `[dependencies.tfhe-cuda-backend] version = "0.16.0"`.
  - `tfhe-cuda-backend-0.16.0/build.rs:31`:
    `if std::env::consts::OS == "linux" {` … `build.rs:143`:
    `panic!("Error: platform not supported, tfhe-cuda-backend not built (only Linux is supported)")`.
  - ⇒ Any `cargo build` of `tfhe` with `features=["gpu"]` on this Windows host
    panics in the build script. No kernel is ever compiled; the failure is a
    hard platform gate, not a missing-tool problem.
- **Execution path chosen:** WSL2 with native NVIDIA CUDA passthrough
  (NVIDIA-supported path; the RTX 3090 is visible inside the distro with the
  host driver). On bedrrom (2026-12-02): distro `Ubuntu-24.04`, driver 621.40,
  CUDA 13.0.88; passthrough verified with `nvidia-smi` inside the distro
  before any run. This is the "different backend, with justification for the
  replacement" clause of the U2 packet: the backend is the same (TFHE-rs
  1.8.2), the *host* is a WSL2 Linux distro because the official platform
  support matrix excludes Windows and the kernel build script refuses
  non-Linux.
- TFHE-rs is the only one of the three candidates whose GPU path is a
  bootstrapped (PBS) FHE scheme — the metric U2 actually asks for (PBS
  latency).
- **Harness fix required (documented, minimal):** as committed at b35d362,
  `backends/tfhe-rs/common.rs` did not compile against tfhe 1.8.2
  (type-inference failures on `decrypt`, plus a cfg-split on
  `decompress_to_gpu`). Fix: UFCS calls
  `FheDecrypt::<T>::decrypt(&ct, &ck)` and a `#[cfg(feature = "gpu")]` split on
  the server-key arm. CPU variant builds and runs clean on the rig after the
  fix (§4.2).

### 2.2 PhantomFHE — documented dead end for this task

- Official docs (encryptorion-lab.gitbook.io): **Linux only — "Windows and
  macOS are not currently supported."** CUDA ≥ 11.0, CMake ≥ 3.20, GCC 9.0.
- Scope mismatch: PhantomFHE is BFV/BGV/CKKS with **no bootstrapping** — it
  cannot produce a PBS latency at all, so it cannot answer U2's headline
  acceptance criterion. Excluded as a benchmark target; recorded for the board.

### 2.3 HEonGPU — documented dead end for this task

- Official repo (belfortlabs/HEonGPU): CMake ≥ 3.30.4, GCC, GMP, CUDA ≥ 11.4,
  OpenSSL ≥ 1.1.0, ZLIB; default archs 80;86;89;90. Linux/GCC-oriented build
  system; no Windows support documented.
- Scope: BFV/CKKS/TFHE on GPU, but the build stack (GMP, multi-stream CUDA C++)
  is a multi-hour build for a scheme family that does not map cleanly onto
  UMBRA's PBS-centric coprocessor. Excluded as a benchmark target; recorded.

## 3. Method

- Harness: `backends/tfhe-rs/` in this repo (standalone crates, not UMBRA
  workspace members — the `tfhe` + `gpu` dependency is heavy and must not
  pollute the `umbra-core` build).
- Ops measured (identical set in GPU and CPU variants, same machine):
  - `fhebool_xor` — one PBS per op → **headline PBS latency**
  - `fheuint8_add` — non-PBS homomorphic add (reference)
  - `fheuint8_mul` — homomorphic mul with carry PBS (secondary PBS-heavy op)
- Timing: 3 warmup ops, adaptive iteration count (~8 s op-time budget, clamped
  50..4000), per-op `Instant`, mean/p50/p95 in µs.
- Correctness gates (decrypt-and-compare: xor/true, 27+3=30, 27×3=81) run
  **before** any timing is reported; a failure aborts the run.
- Peak VRAM sampled via `nvidia-smi` every 200 ms during timed loops; GPU-key
  footprint measured as VRAM delta around `decompress_to_gpu()`.
- Key/ciphertext sizes from the API (bytes).
- The exact `tfhe` resolved version + checksum is read from the build's
  `Cargo.lock` and recorded below.

## 4. Results

### 4.1 tfhe-rs GPU (rig / bedrrom, WSL2, CUDA 13.0.88)

Run 2026-12-01 23:00:18 CST (= 2026-12-02 05:00:18 UTC, log-file
`LastWriteTime`), exit 0, `docs/evidence/runs/u2-gpu-bedrrom-20261202.log`.
Pre-run GPU idle: 553 MiB used (Windows desktop session), 2 % utilization,
P8. Peak VRAM confirmed two ways: harness 200 ms sampling (2,026 MiB) and
external `nvidia-smi` samples every 45 s during the run (2,026 MiB max —
same value, independent samplers). Build: release, 7 m 54 s
(`Finished release profile in 7m 54s`, 0 errors), binary 28,739,000 B.

tfhe resolved: **1.8.2** (Cargo.lock checksum
`f7c68a185ef0d2287eeb9ae3123e6d0f927dc3a33cc9ff393e59987104dcb816`), built
with `cuda-toolkit-13-0` (nvcc V13.0.88), arch `sm_86`.

| op | iters | mean µs | p50 µs | p95 µs |
|---|---|---|---|---|
| fhebool_xor (PBS) | 678 | 11859.524 | 11709.000 | 12530.000 |
| fheuint8_add | 219 | 38023.849 | 38020.000 | 39939.000 |
| fheuint8_mul (carry PBS) | 106 | 76739.151 | 76705.000 | 78852.000 |

| Key / ciphertext | value |
|---|---|
| client key | 31,305 B |
| compressed server key | 241,254,798 B (230.1 MiB) |
| GPU-key VRAM delta around `decompress_to_gpu()` | 1,471 MiB |
| FheBool ciphertext (in-memory) | 192 B |
| FheUint8 ciphertext (in-memory) | 192 B |
| VRAM at run start / peak | 553 MiB / 2,026 MiB |

params: `ConfigBuilder::default() + use_dedicated_oprf_key(true)`,
CudaServerKey on GPU (tfhe 1.8.2). Correctness: passed
(xor==true, 27+3==30, 27×3==81).

### 4.2 tfhe-rs CPU (rig / bedrrom, native Windows, MSVC rustc 1.100.1)

Run 2026-12-01 21:32:39–21:33:12 CST (bedrrom local, UTC-6; = 2026-12-02
03:32:39–03:33:12 UTC), wall 33 s, exit 0,
`docs/evidence/runs/u2-cpu-bedrrom-20261202.log`. Pre-run GPU idle (571 MiB
desktop, 2 %, P8).

| op | iters | mean µs | p50 µs | p95 µs |
|---|---|---|---|---|
| fhebool_xor (PBS) | 318 | 25657.764 | 25104.000 | 26845.000 |
| fheuint8_add | 99 | 79600.596 | 80253.000 | 81226.000 |
| fheuint8_mul (carry PBS) | 50 | 193134.080 | 185642.000 | 224437.000 |

| Key / ciphertext | bytes |
|---|---|
| client key | 31268 |
| compressed server key | 60227968 |
| FheBool ciphertext (in-memory) | 160 |
| FheUint8 ciphertext (in-memory) | 88 |

params: `ConfigBuilder::default()`, CPU server key (tfhe 1.8.2).

### 4.3 Paired `umbra-core` CPU NTT baseline

#### 4.3a rig / bedrrom (run 2026-12-01 23:05:54 CST = 2026-12-02 05:05:54 UTC; MSVC rustc 1.100.1, release, single-threaded)

Run exit 0, `docs/evidence/runs/u2-ntt-bedrrom-20261202.log`.
`umbra-cpu-bench --n 1024,2048,4096`
(`C:\Users\hermes\UMBRA\target\release\umbra-cpu-bench.exe`, 54,000 B).
Pre-run GPU idle: 553 MiB (desktop session). All correctness gates passed
(xor/add/mul round-trips) before timing.

| N | op | mean µs | p50 µs | p95 µs | iters |
|---|---|---|---|---|---|
| 1024 | fwd | 96.258 | 96.600 | 97.900 | 1953 |
| 1024 | inv | 110.175 | 108.600 | 112.700 | 1953 |
| 1024 | mul | 358.894 | 352.800 | 385.300 | 1953 |
| 2048 | fwd | 206.539 | 204.600 | 210.500 | 976 |
| 2048 | inv | 235.898 | 235.200 | 241.300 | 976 |
| 2048 | mul | 770.410 | 771.800 | 804.000 | 976 |
| 4096 | fwd | 448.515 | 449.300 | 466.700 | 488 |
| 4096 | inv | 505.493 | 498.700 | 530.800 | 488 |
| 4096 | mul | 1638.892 | 1608.500 | 1743.100 | 488 |

Cross-machine note: bedrrom (i5-9400F, 6C/6T) runs a forward NTT at N=1024
in 96.258 µs vs 41.025 µs on alien (i9-11900KF, §4.3b) — the generational
CPU gap is real and must be accounted for in any cross-machine comparison.
U3's fused-kernel target is N=8192/16384 at the coprocessor's natural
moduli; the N-scaling trend here (≈1.87× 1024→2048 fwd, ≈2.17×
2048→4096 fwd) is the CPU cost curve it has to beat.

#### 4.3b seat / alien (HERMES-U1, 2026-12-01, MSVC rustc 1.100.0)

From `crates/umbra-eval/baseline/cpu-baseline-msvc.json` (fresh run
2026-12-01, release, q=998244353, single-threaded; all correctness gates
passed):

| N | fwd mean µs | inv mean µs | mul mean µs |
|---|---|---|---|
| 1024 | 41.025 | 42.338 | 148.875 |
| 2048 | 86.724 | 91.024 | 320.880 |
| 4096 | 196.297 | 195.006 | 702.129 |

(p50/p95 in the JSON file.)

## 5. Speedup claims

GPU vs CPU, same machine (bedrrom), tfhe-rs 1.8.2 GPU variant (§4.1) vs CPU
variant (§4.2), per-op mean latency:

| op | CPU mean µs (§4.2) | GPU mean µs (§4.1) | speedup |
|---|---|---|---|
| fhebool_xor (PBS) | 25657.764 | 11859.524 | 2.16× |
| fheuint8_add | 79600.596 | 38023.849 | 2.09× |
| fheuint8_mul (carry PBS) | 193134.080 | 76739.151 | 2.52× |

Comparison caveats:
- GPU-vs-CPU speedups are per-backend-pair (tfhe-rs GPU vs tfhe-rs CPU, same
  machine = bedrrom), the pairing the U2 packet requires.
- Config delta, recorded not hidden: the GPU variant runs with
  `use_dedicated_oprf_key(true)` + `CudaServerKey` (server key 241,254,798 B
  compressed, GPU ciphertexts 192 B) while the CPU variant runs plain
  `ConfigBuilder::default()` (server key 60,227,968 B, ciphertexts 160/88 B).
  The speedup above is the headline tfhe-rs 1.8.2 GPU/CPU comparison as the
  backend ships; a same-config A/B on GPU is out of U2 scope.
- Iteration counts differ per op because the harness budget is adaptive
  (target wall time per op); per-op latency, not iteration count, is the
  compared quantity.
- The `umbra-core` NTT baseline is a different library's primitives — paired
  as the reference CPU NTT number only (same-machine pairing: §4.3a).
- Machine labels: every row above states its machine; no row mixes the two.

### 5.1 Batch-throughput addendum (U2B — assigned in PR #2 review, 2026-12-02)

Scope per the assignment: (1) FheBool XOR batch sweep, single thread,
batch 1/32/128/512/2048; (2) stream sweep at batch 512/2048 across
1/4/8/16 CUDA streams — the batch is split into `streams` equal slices of
`batch/streams` ciphertexts, and each worker thread runs
`n_batches_per_thread` timed slice passes (chosen to target ~8 s of wall,
clamped to 1..50): total_ops = batch × n_batches_per_thread, i.e. 512 for
batch 512/1 stream and 2,048 for the other seven configs; (3)
resident-server-key check (the GPU key is decompressed
exactly once and held for the whole sweep; the one-time VRAM delta must not
repeat); (4) CPU comparison at batch 512/2048; (5) saturation read. Same
machine (§1a), same backend (tfhe 1.8.2, Cargo.lock checksums as §4.1).
Same correctness convention: every timed config first runs a
decrypt-and-compare gate over its full measured batch (per thread, for
stream configs) — `gate PASSED` in the progress log — and a gate failure
aborts the run. Seed `0x544251545f423030` (the "U2B-BS" tag + date, as
logged in the JSON `seed` field), per-config
rule `SEED ^ batch*1000003 ^ streams*7919 ^ phase_id`. Run: 2026-12-02,
wall 950.8 s (`elapsed_s` in the log), pre-run GPU 553 MiB / 0 % (progress
line 1), post-run 9,348 MiB resident (progress line 45). Release build of
`backends/tfhe-rs/batch/` (standalone variant crate), binary 27,818,040 B,
final link `Finished release profile [optimized] target(s) in 1.59s` on the cached tfhe/CUDA
dependency graph. Logs:
`docs/evidence/runs/u2b-batch-bedrrom-20261202.log` (harness JSON),
`u2b-batch-bedrrom-20261202.stderr.log` (progress),
`u2b-batch-bedrrom-20261202.stdout.json` (wrapper stdout),
`u2b-batch-bedrrom-20261202.log.raw` (pre-fix raw bytes — see the §6 note).

**Batch sweep — single thread, 16-stream resident key** (ms/op =
per-ciphertext mean; wall = timed phase; p50 = p95 for the n=1 rows):

| batch | ms/op mean | ops/s | batch p50 µs | batch p95 µs | n_batches | wall s | util max % |
|---|---|---|---|---|---|---|---|
| 1 | 14.5728 | 68.621 | 14435.000 | 15158.000 | 564 | 8.219 | 84 |
| 32 | 12.0157 | 83.225 | 383563.000 | 389519.000 | 21 | 8.075 | 93 |
| 128 | 11.9988 | 83.341 | 1536390.000 | 1545212.000 | 5 | 7.679 | 93 |
| 512 | 12.0248 | 83.161 | 6156705.000 | 6156705.000 | 1 | 6.157 | 93 |
| 2048 | 12.1651 | 82.202 | 24914199.000 | 24914199.000 | 1 | 24.914 | 94 |

**Stream sweep** (total_ops per config: 512 for batch 512/1 stream, 2,048
for the other seven; throughput is wall-based;
per-thread slice wall quoted in both observed forms — JSON mean of the
per-thread warm-slice walls, and the progress-log median):

| batch | streams | wall s | ops/s | ms/op | slice mean ms | slice median ms | peak MiB | util max % |
|---|---|---|---|---|---|---|---|---|
| 512 | 1 | 6.371 | 80.369 | 12.4426 | 6163.901 | 6163.901 | 9356 | 94 |
| 512 | 4 | 8.001 | 255.963 | 3.9068 | 1926.428 | 1934.403 | 9362 | 100 |
| 512 | 8 | 9.204 | 222.505 | 4.4943 | 2149.107 | 2158.830 | 9368 | 100 |
| 512 | 16 | 9.116 | 224.661 | 4.4511 | 2219.473 | 2266.156 | 9412 | 99 |
| 2048 | 1 | 25.054 | 81.742 | 12.2336 | 25082.954 | 25082.954 | 9476 | 94 |
| 2048 | 4 | 8.722 | 234.819 | 4.2586 | 8076.129 | 8071.139 | 9476 | 100 |
| 2048 | 8 | 10.756 | 190.404 | 5.2520 | 10647.169 | 10621.143 | 9476 | 99 |
| 2048 | 16 | 9.549 | 214.477 | 4.6625 | 9872.623 | 9920.989 | 9476 | 99 |

**CPU comparison** (single thread, same config family, gated):

| batch | warm ms | wall s | ops/s | ms/op |
|---|---|---|---|---|
| 512 | 9549.750 | 9.692 | 52.829 | 18.9291 |
| 2048 | 38588.438 | 38.609 | 53.044 | 18.8521 |

**Key footprint and resident check.** Client key 31,305 B and compressed
server key 241,254,798 B — identical to §4.1 (same config family). The U2B
key is decompressed with `decompress_to_specific_gpu(
CustomMultiGpuIndexes(16))` in 2.583 s; the 16-stream GPU key costs
**8,767 MiB** vs the 1,471 MiB default single-stream decompress of §4.1
— 5.96×, 35.7 % of the 24,576 MiB card. VRAM trace: 553 MiB (start, idle)
→ 9,320 (post-decompress) → 9,348 (post-GPU phases) → **9,476 peak (38.6
%)** → 9,348 (end). Resident check **passed**: exactly one decompress; the
one-time delta does not repeat across the 15.8 min sweep; end VRAM is
post-decompress plus the ciphertext working set. Peak VRAM grows 9,356 →
9,476 MiB as the measured ciphertext batch grows 512 → 2,048.

**Saturation read.**
1. Batching a single thread does not amortize the per-op cost: ms/op is
   14.5728 at batch 1, then flat at 11.9988–12.1651 across batch
   32–2,048. A single-op PBS on the 16-stream key costs 11.9988–12.4426 ms
   per ciphertext (+1.2 % to +4.9 % vs the 1-stream key's 11,859.524 µs,
   §4.1); single-thread throughput is flat at 82.202–83.341 ops/s for
   batch ≥ 32
   (68.621 at batch 1, launch-bound).
2. Throughput scales with stream concurrency and saturates at 4 streams:
   batch 512 goes 80.369 → 255.963 ops/s (3.18×) at 4 streams, then
   declines to 222.505 (8) and 224.661 (16); batch 2,048: 81.742 →
   234.819 (2.87×) at 4, then 190.404 (8), 214.477 (16). `util_max`
   reaches 99–100 % from 4 streams up. The RTX 3090 (sm_86) is
   compute-saturated at ~4 concurrent PBS streams; 8/16 streams only add
   contention (wall time increases).
3. Vs CPU: 1.55–1.57× single-stream; 4.85× at batch 512 (255.963 /
   52.829 ops/s) and 4.43× at batch 2,048 (234.819 / 53.044 ops/s) at 4
   streams. CPU is flat at ~53 ops/s regardless of batch (18.8521–18.9291
   ms/op) — the same flat shape as GPU single-thread, so the GPU:CPU gap
   is a constant per-op factor, not a batch effect.
4. Footprint trade: the 16-stream key (8,767 MiB) buys the concurrency
   headroom; peak 9,476 MiB still leaves ~2.6× headroom for co-located
   16-stream keys per 3090 (vs ~12× for 1-stream keys, §7 conclusion).

Caveats:
- The stream sweep re-ran the batch 512/2,048 single-thread configs
  (fresh ciphertexts, separate gate); its single-thread rows (80.369 /
  81.742 ops/s) differ slightly from the batch-sweep single-thread rows
  (83.161 / 82.202 ops/s) — both quoted as logged.
- The 16-stream key's per-op cost (12.0–12.4 ms) is measured on a
  different decompress choice than §4.1 (default); the two are comparable
  and are reported separately.
- Per-thread slice stats appear in two observed forms (JSON mean vs
  progress-log median), differing by ≤ 2.1 %; both are quoted.

## 6. Commands for every run

All bedrrom runs execute inside WSL2 (Ubuntu 24.04.5, kernel
6.18.58.1-microsoft-standard-WSL2) with the source mirrored to ext4 at
`/root/u2/umbra` (avoids /mnt/c I/O). Toolchain: rustup stable 1.100.1,
CUDA 13.0 (`cuda-keyring_1.1-1_all.deb` + `apt-get install
cuda-toolkit-13-0`), nvcc V13.0.88.

GPU build (the recipe that works — see the CMakeCache note below):

```bash
ssh hermes@bedrrom "wsl -d Ubuntu-24.04 -u root -- bash /root/u2/build-gpu.sh"
```

`/root/u2/build-gpu.sh` (full text):

```bash
#!/bin/bash
cd /root/u2/umbra/backends/tfhe-rs/gpu
export PATH=/usr/local/cuda/bin:/usr/local/cuda/lib64:/usr/local/cuda/extras/CUPTI/lib64:/root/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export CUDAToolkit_ROOT=/usr/local/cuda
export CUDACXX=/usr/local/cuda/bin/nvcc
export CMAKE_CUDA_COMPILER=/usr/local/cuda/bin/nvcc
source /root/.cargo/env
echo "nvcc: $(nvcc --version | grep release)"
echo "PATH=$PATH" > /root/u2/gpu-build.log
cargo build --release >> /root/u2/gpu-build.log 2>&1
rc=$?
tail -50 /root/u2/gpu-build.log
echo BUILD_EXIT $rc
exit $rc
```

Build pitfall (cost 3 failed attempts): after any configure failure, the
stale `CMakeCache.txt` in
`target/release/build/tfhe-cuda-*/*/out/build/` caches
`CMAKE_CUDA_COMPILER:FILEPATH=NOTFOUND` and CMake reuses it on every
re-configure, so adding nvcc to PATH is not enough. Always
`rm -rf target/release/build/tfhe-cuda-common target/release/build/tfhe-cuda-backend`
between failed and retried GPU builds.

GPU eval (WSL, machine idle; nvidia-smi sampled before/during/after):

```bash
ssh hermes@bedrrom "wsl -d Ubuntu-24.04 -u root -- bash -c 'cd /root/u2/umbra/backends/tfhe-rs/gpu && ./target/release/umbra-eval-tfhe-gpu --iterations 100 > /root/u2/u2-gpu-bedrrom-20261202.log 2>&1; echo EXIT \$?'"
```

CPU eval (native Windows, MSVC; the exact invocation as run — no flags,
adaptive iteration budget):

```bash
ssh hermes@bedrrom "powershell -NoProfile -Command \"cd C:\Users\hermes\UMBRA\backends\tfhe-rs\cpu; .\target\release\umbra-eval-tfhe-cpu.exe\""
```

NTT baseline (MSVC, Windows side of bedrrom, machine idle):

```bash
ssh hermes@bedrrom "powershell -NoProfile -Command \"cd C:\Users\hermes\UMBRA; .\target\release\umbra-cpu-bench.exe --n 1024,2048,4096\""
```

U2B batch throughput (machine idle; source mirrored to `/root/u2/umbra` as
above; the `batch/` harness crate and `run-batch.sh` are committed on this
branch):

```bash
# build (release; tfhe/CUDA dependency graph cached from the U2 build;
# staged wrapper: CUDA toolkit autodetect, cargo build --release in
# backends/tfhe-rs/batch, CARGO_EXIT=0, final link "Finished release
# profile [optimized] target(s) in 1.59s")
ssh hermes@bedrrom "wsl -d Ubuntu-24.04 -u root -- bash /mnt/c/Users/hermes/u2b-build3-lf.sh"

# sweep (staged wrapper: PATH incl. cargo; cd backends/tfhe-rs;
# ./run-batch.sh > /root/u2/u2b-run-stdout.json 2> /root/u2/u2b-run-stderr.log)
ssh hermes@bedrrom "wsl -d Ubuntu-24.04 -u root -- bash /mnt/c/Users/hermes/u2b-run-lf.sh"
```

(Exact run outputs: `docs/evidence/runs/u2-gpu-bedrrom-20261202.log`,
`u2-cpu-bedrrom-20261202.log`, `u2-ntt-bedrrom-20261202.log`,
`u2b-batch-bedrrom-20261202.log`, `u2b-batch-bedrrom-20261202.stderr.log`,
`u2b-batch-bedrrom-20261202.stdout.json`,
`u2b-batch-bedrrom-20261202.log.raw`. Note on the U2B `.log`: the run's
`run-batch.sh` metadata-merge step aborted because the binary emitted the
hex seed unquoted (invalid JSON — pre-fix bytes preserved as `.log.raw`);
the committed `.log` is that raw output with **only** the seed token quoted
and `0x`-prefixed (single diff at byte 5523 of 5,620) — exactly what the
fixed harness on this branch prints. All measured values are byte-identical
between `.raw` and `.log`.)

## 7. Conclusion

- The tfhe-rs 1.8.2 GPU backend does not build on native Windows
  (`build.rs` hard gate, §2.1). The WSL2 route works end-to-end on bedrrom:
  release build 7 m 54 s (0 errors), eval correct on all three ops, all
  latency + VRAM + key-size numbers measured in §4.
- Headline measured result: **11.86 ms mean per PBS (FheBool xor) on the
  RTX 3090 (sm_86) vs 25.66 ms on the same rig's 6-core i5-9400F — 2.16×**;
  FheUint8 carry PBS (mul) 2.52×. First measured GPU numbers for the UMBRA
  backend evaluation.
- Coprocessor footprint: GPU server key 241.3 MB compressed (4.0× the CPU
  variant's 60.2 MB); decompressed GPU key consumes 1,471 MiB VRAM; total
  peak 2,026 MiB of 24,576 MiB — one 3090 holds one coprocessor instance
  with ~12× headroom. Multi-instance sizing is a U3+ design input.
- NTT reference (umbra-core, bedrrom): forward N=4096 = 448.515 µs
  single-core. U3's fused CUDA kernel targets N=8192/16384 — its numbers
  will be measured, not extrapolated from this curve.
- Every result above is machine-labeled (bedrrom vs alien), each with its
  machine header, and backed by the run logs in `docs/evidence/runs/`.
- Next: HERMES-U3 — fused NTT kernel behind `umbra-cuda`'s `NttBackend`
  trait, correctness gate before any timing.
