# BIONIC-U1 — fresh-clone reproduction on a Windows/CUDA rig

Date: 2026-12-04 (UTC). Seat: Bionic (local seat). Credit: kshot.

## Scope disclosure — read first

This reproduction ran on **the same physical machine as alien** (hostname `ALIEN`,
dual RTX 3090, WSL octanode present). It is therefore a **fresh-clone reproducibility
check**, not independent-second-machine hardware evidence: the task brief described
this seat as running on a second rig, but only one machine exists in this workspace.
Every number below was observed in the runs described here and nowhere else; nothing
is copied from alien's gate logs or other evidence files.

## Machine (as observed)

| Item | Value | Source |
|---|---|---|
| CPU | 11th Gen Intel Core i9-11900KF @ 3.50GHz | Win32_Processor |
| RAM | 128 GB | Win32_ComputerSystem |
| OS | Microsoft Windows 11 Home, OS build 26200 (system environment) | session env metadata |
| GPU | 2× NVIDIA GeForce RTX 3090, 24576 MiB each | nvidia-smi |
| Driver | 621.47 (CUDA UMD 13.5) | nvidia-smi |
| CUDA toolkit | nvcc release 13.3, V13.3.73 | nvcc --version |
| Rust | rustc/cargo 1.100.0 | rustc --version / cargo --version |
| MSVC | BuildTools 2022, toolset 14.44.35207 (VsDevCmd x64) | cl.exe path |
| .NET SDK | 8.0.428 | dotnet --list-sdks |

Resident local model server (`llama-server`) was loaded across both cards throughout
(~23.5 GB + ~18.9 GB VRAM in use); it was never unloaded for these runs. No UMBRA
code was modified. The only environment step: cargo commands were run from a Visual
Studio developer environment (VsDevCmd -arch=x64), standard practice for MSVC-hosted
Rust/CUDA builds on Windows.

## Clone

- Repo: https://github.com/Kshot3000/UMBRA, fresh `gh repo clone` into a clean, empty
  directory — no existing checkout, no carried-over build artifacts.
- **Main head cloned: `3cb549e8fbe439d7ad5d412c930b9b3c5810aab0`** ("Merge pull request
  #62"), verified with `git rev-parse HEAD`; tree clean before and after all runs.

## Step 2 — default test suite: PASS

Command (from repo root, VsDevCmd x64):

    cargo test --workspace

Observed result: **55 passed / 0 failed**, exit code 0.
Split as printed by the run: umbra-core lib 46 passed, umbra-cuda 3 passed,
umbra-midnight 6 passed; all other binaries/doc-tests 0 tests. Full log retained
locally (`default-suite.log`, 53.7 s wall including cold compile).

## Step 3 — CUDA suite on this rig's Windows runtime: CANNOT BUILD at this head (finding)

Command:

    cargo test --workspace --features umbra-cuda/cuda

Observed result: **build failure, exit code 101** — the `cuda` feature cannot compile
on a native Windows MSVC host at main head `3cb549e`. Exact output (abridged only by
cargo's own paths):

    error: failed to run custom build command for `umbra-cuda v0.1.0`
      cargo:rerun-if-changed=kernels/fused_ntt.cu
      crates\umbra-cuda\kernels\fused_ntt.cu(50): error: expected a ">"
                (static_cast<unsigned __int128>(x) * g_mu) >> 62);
      1 error detected in the compilation of "kernels/fused_ntt.cu".
      thread 'main' panicked at crates\umbra-cuda\build.rs:52:5:
      feature `cuda`: nvcc failed on kernels/fused_ntt.cu

Cause: MSVC's nvcc rejects `unsigned __int128` (the only occurrence in the repo), and
this head's `build.rs` additionally assumes GNU tooling (`ar`, `.o/.a`) that a stock
Windows host does not provide. This is the defect class PR #59 addresses; #59 was
**not merged into main** as of this clone. Per task rules: reported, not forced, not
patched — no numbers borrowed from any other machine or run.

## Step 4 — tally demo end-to-end: PASS, reads exactly 397

Command:

    cargo run -p umbra-node --bin umbra-tally-demo

Observed output (verbatim tail):

    tally encoding: scale=q/4096, totals unambiguous up to 2047
    tally: 5 contributions -> decrypted total 397 (expected 397)
    scope: addition-only tally — no winner selection, no bid comparison, no reserve enforcement
    demo OK: commit -> compute -> settle verified end to end

Exit code 0. **Settled tally reads 397**, matching the released contract's verified value.

## Step 5 — desktop console smoke check: NOT RUNNABLE from a fresh main clone (finding)

The task asked to build/run "the UMBRA Windows console from the repo (follow its
README)". At main head `3cb549e` **no console app exists in the repository**: there is
no `apps/` directory, and the root README contains zero mentions of a console or
desktop app (`grep -in "console\|desktop" README.md` → no matches). The Windows
console lives only on the unmerged console-stack PRs (#28–#32), which are gated in a
separate workstream. Per task rules this is reported as-is; nothing was forced and no
branch outside main was substituted for the smoke check.

## Summary of observed results (this machine, this run only)

| Step | Result |
|---|---|
| Clone head | `3cb549e8fbe439d7ad5d412c930b9b3c5810aab0`, clean tree |
| Default suite | **55 passed / 0 failed** (exit 0) |
| CUDA suite (native Windows) | **build failure, exit 101** — `unsigned __int128` in fused_ntt.cu(50); fixed by unmerged PR #59 |
| Tally demo | **397**, "demo OK", exit 0 |
| Console smoke | not runnable from main — console exists only on unmerged stack PRs |

No UMBRA source was modified. Environment changes: none beyond running builds inside
the standard VS developer environment; a portable Node.js v26.14.0 was downloaded to
the session workspace for unrelated tooling and is not referenced by any result above.