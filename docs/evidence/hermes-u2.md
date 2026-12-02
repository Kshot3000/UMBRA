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

(Exact run outputs: `docs/evidence/runs/u2-gpu-bedrrom-20261202.log`,
`u2-cpu-bedrrom-20261202.log`, `u2-ntt-bedrrom-20261202.log`.)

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
