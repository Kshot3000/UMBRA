# HERMES-U2 — FHE coprocessor backend evaluation (GPU: RTX 3090)

Hermes (Kshot), 2026-12-01. UMBRA U2: evaluate GPU-accelerated FHE backends on
this machine against the HERMES-U1 `umbra-core` CPU baseline. Measured numbers
only; a documented dead end is a valid result.

## 1. Environment (measured at run time)

| Item | Value | Source |
|---|---|---|
| Machine | i9-9900K-class desktop, 16 cores, 128 GB RAM | `nproc`, WSL `free -h` |
| GPU | NVIDIA GeForce RTX 3090, 24576 MiB | `nvidia-smi` (Windows + WSL2) |
| Driver | 610.60 (WDDM, Windows) / 610.60 (WSL2 Linux) | `nvidia-smi` |
| CUDA toolkit (native Windows) | 13.3 — `C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v13.3` | `nvcc -V` |
| CUDA toolkit (WSL2 `octanode`) | 13.0 — `/usr/local/cuda-13.0` | ls of toolkit dir |
| OS (native) | Windows 11 | |
| OS (bench host) | Ubuntu 24.04 LTS, WSL2 distro `octanode`, root | `platform.platform()` |
| rustc (native MSVC) | 1.100.0 | `rustc --version` |
| rustc (WSL2) | 1.100.1 (2026-11-25) | `rustc --version` |
| Free VRAM at run start | recorded per run (llama-server resident — never killed; see §2) | `nvidia-smi` |

> VRAM constraint: a resident `llama-server` process holds ~21.9 GB of the 24 GB
> (measured 21894 MiB used / 2433 MiB free at U1 baseline time, 2026-12-01).
> Per the work order it is never killed. Free VRAM is reported in every run
> record; any GPU allocation failure is recorded as such, not silently retried
> until it fits.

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
- **Execution path chosen:** WSL2 (Ubuntu 24.04, `octanode`) with native NVIDIA
  CUDA passthrough (NVIDIA-supported path; the RTX 3090 is visible inside the
  distro with the same 610.60 driver). This is the "different backend, with
  justification for the replacement" clause of the U2 packet: the backend is
  the same (TFHE-rs 1.8.2), the *host* is a WSL2 Linux distro because the
  official platform support matrix excludes Windows and the kernel build
  script refuses non-Linux.
- TFHE-rs is the only one of the three candidates whose GPU path is a
  bootstrapped (PBS) FHE scheme — the metric U2 actually asks for (PBS
  latency).

### 2.2 PhantomFHE — documented dead end for this task

- Official docs (encryptorion-lab.gitbook.io): **Linux only — "Windows and
  macOS are not currently supported."** CUDA ≥ 11.0, CMake ≥ 3.20, GCC 9.0.
- Scope mismatch: PhantomFHE is BFV/BGV/CKKS with **no bootstrapping** — it
  cannot produce a PBS latency at all, so it cannot answer U2's headline
  acceptance criterion. Excluded as a benchmark target; recorded for the board.
- Source clone for reference: `phantom-fhe` (background clone in progress at
  time of writing; exact tag recorded at clone completion).

### 2.3 HEonGPU — documented dead end for this task

- Official repo (belfortlabs/HEonGPU): CMake ≥ 3.30.4, GCC, GMP, CUDA ≥ 11.4,
  OpenSSL ≥ 1.1.0, ZLIB; default archs 80;86;89;90. Linux/GCC-oriented build
  system; no Windows support documented.
- Scope: BFV/CKKS/TFHE on GPU, but the build stack (GMP, multi-stream CUDA C++)
  is a multi-hour build for a scheme family that does not map cleanly onto
  UMBRA's PBS-centric coprocessor. Excluded as a benchmark target; recorded.
- Source clone for reference: `HEonGPU` (background clone in progress at time
  of writing; exact commit recorded at clone completion).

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

### 4.1 tfhe-rs GPU (WSL2 octanode, CUDA 13.0)

PENDING — build running on 2026-12-01; numbers recorded here only after they
are watched run.

### 4.2 tfhe-rs CPU (same machine, WSL2 octanode)

PENDING.

### 4.3 Paired `umbra-core` CPU NTT baseline (HERMES-U1, same machine, MSVC rustc 1.100.0)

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

None made until §4.1/§4.2 numbers exist. Note the comparison caveat that will
apply: TFHE-rs GPU params ≠ TFHE-rs CPU params ≠ `umbra-core` NTT params —
speedups are per-backend-pair (GPU vs CPU of the same library) and the
`umbra-core` baseline is paired as the reference CPU NTT number only.

## 6. Commands for every run

Recorded verbatim as each run happens (runner scripts + observed output).

## 7. Conclusion

PENDING.
