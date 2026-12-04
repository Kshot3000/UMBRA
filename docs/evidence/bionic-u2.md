# BIONIC-U2 — benchmark reproduction attempt on a Windows/CUDA rig

Date: 2026-12-04 (UTC). Seat: Bionic (local seat). Credit: kshot.

## Scope disclosure — read first

Two disclosures, both material to how these results may be used:

1. **This rig is alien.** The task brief describes this seat as running on a second
   machine with "a different host" CPU, as a control experiment against alien's
   measurements. In fact this workspace contains exactly one physical machine —
   hostname `ALIEN`, the same Intel i9-11900KF host and the same two RTX 3090s that
   produced every published UMBRA figure. **A second-host control experiment is not
   possible from this workspace**, and no number below can serve as independent-hardware
   evidence. This file reports what was observed here, plainly labelled.
2. **No benchmark produced a figure.** All three required benchmarks fail to build on
   native Windows at the current main head (details per item below). Per the task rule —
   "a documented gap is a valid result" — each item is reported as a gap with its exact
   observed output. No numbers were improvised, borrowed, or estimated; there are no
   warm-up or steady-state figures because nothing ran to completion.

## Machine (as observed)

| Item | Value | Source |
|---|---|---|
| CPU | 11th Gen Intel Core i9-11900KF @ 3.50GHz | Win32_Processor |
| RAM | 128 GB | Win32_ComputerSystem |
| OS | Microsoft Windows 11 Home, OS build 26200 | system environment |
| GPU | 2× NVIDIA GeForce RTX 3090, 24576 MiB each | nvidia-smi |
| Driver | 621.47 (CUDA UMD 13.5) | nvidia-smi |
| CUDA toolkit | nvcc release 13.3, V13.3.73 | nvcc --version |
| Rust | rustc/cargo 1.100.0 | rustc --version |

**What else was running during the attempts:** the resident local model server
(`llama-server`) loaded across both cards — nvidia-smi at attempt time: GPU 0
23,638/24,576 MiB used (3% util), GPU 1 18,908/24,576 MiB used (0% util). Nothing else
heavy. It was never unloaded for these runs.

## Tree

- Worked from the BIONIC-U1 fresh clone (`gh repo clone` into a clean directory; no
  carried-over artifacts beyond U1's own build outputs in `target/`).
- `git fetch origin --prune` + `git pull origin main` → **"Already up to date."** The
  clone was not behind, so the task's re-run-the-default-suite precondition does not
  apply. (U1 ran the default suite green at this same head: 55 passed / 0 failed.)
- **Head benchmarked: `3cb549e8fbe439d7ad5d412c930b9b3c5810aab0`** (verified with
  `git rev-parse HEAD` immediately before the attempts; tree clean).
- PR #59 state at run time: **OPEN, not merged** (`gh pr view 59` → state OPEN).

## Benchmark items — exact commands and observed results

All three examples live in `umbra-cuda` and require `--features cuda`, which invokes
`build.rs` → nvcc on `kernels/fused_ntt.cu`. Commands were run unmodified, from a
Visual Studio developer environment (VsDevCmd -arch=x64), release profile.

### 1. NTT benchmark — forward NTT + polynomial multiplication (N=1024, N=4096)

    cargo run --release -p umbra-cuda --features cuda --example ntt_bench

**Observed: build failure; no figures produced.** Cargo reported the custom build
command for `umbra-cuda` failed; nvcc output (verbatim):

    crates\umbra-cuda\kernels\fused_ntt.cu(50): error: expected a ">"
              (static_cast<unsigned __int128>(x) * g_mu) >> 62);
    1 error detected in the compilation of "kernels/fused_ntt.cu".
    thread 'main' panicked at crates\umbra-cuda\build.rs:52:5:

### 2. Batched NTT benchmark (same workloads, batch grid)

    cargo run --release -p umbra-cuda --features cuda --example ntt_batch_bench

**Observed: build failure; identical error and root cause as item 1.** No figures.

### 3. External-product benchmark — single, then batched E=64 and E=512 (u4.md Step 3 shape)

    cargo run --release -p umbra-cuda --features cuda --example ep_bench

(`ep_bench.rs` iterates `for e in [64usize, 512]` internally — no arguments needed.)

**Observed: build failure; identical error and root cause as item 1.** No figures.

### Root cause (shared by all three items)

MSVC's nvcc rejects the `unsigned __int128` expression at `fused_ntt.cu(50)` — the
only occurrence in the repo — and this head's `build.rs` additionally assumes GNU
tooling (`ar`, `.o/.a`) absent on a stock Windows host. This is exactly the defect
class PR #59 rewrites (64-bit-only Barrett quotient + MSVC-aware packaging); #59 was
open at run time. Consistent with BIONIC-U1 step 3, which recorded the same failure
at the same head. Per task rules: reported, not forced, not patched — no code changes
were made to make anything build or run faster.

## Host comparison (required section)

**My figures neither support nor contradict the host-bound finding, because this run
produced zero GPU figures — and, more fundamentally, because this rig is not a second
host.** It shares alien's exact CPU (i9-11900KF) and GPUs (2× RTX 3090), so even a
successful run here would be same-hardware reproduction data, not an independent-host
control. The U4 finding — host-side preparation/allocation/transfers dominating at the
external-product sizes measured (~10 µs kernel floor inside a ~154 µs batched op) —
stands or falls on measurements from genuinely different hosts, of which this workspace
has none. The only new fact established here: the native-Windows CUDA build blocker
persists at current main (`3cb549e`), identical to U1's observation.

**Path not taken (noted for Muse, not executed):** the repo's WSL2 toolchain (octanode,
gcc/nvcc 13.0) builds these same examples — but that environment is alien's documented
gate lane under this task's boundary rules, and any figures from it would be same-host
data presented as a control. If same-machine reproduction numbers are wanted anyway,
that is a scope decision for Muse/Kyle, not something to improvise here.

## Summary

| Item | Result |
|---|---|
| Head | `3cb549e8fbe439d7ad5d412c930b9b3c5810aab0` (up to date; #59 open) |
| ntt_bench | build failure — no figures (documented gap) |
| ntt_batch_bench | build failure — no figures (documented gap) |
| ep_bench (E=64/512) | build failure — no figures (documented gap) |
| Host comparison | impossible from this workspace — same host as alien; stated plainly above |

No UMBRA source modified. No numbers copied from any other evidence file; the alien
figures referenced in the Host-comparison section are quoted only as the finding under
discussion, attributed to u4.md.