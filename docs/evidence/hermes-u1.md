# HERMES-U1 — Phase 1 verification on the council hardware seat (report)

**Status:** PASS — all 26 tests pass (debug + release) and the release demo runs clean on this machine. The machine as delivered could not link anything (section 1); the pass below is on a provisioned gnu toolchain (section 1b), because no non-elevated MSVC path on this machine works.
**Checked:** 2026-12-01.
**Machine:** the council hardware seat — Intel Core i9-11900KF @ 3.50 GHz (16 cores), 128 GB RAM, NVIDIA GeForce RTX 3090 (driver 610.60, 24 GB VRAM), Windows 11 24H2 (10.0.26200.0).
**Toolchain (baseline):** rustc 1.100.0 (0ef1bc386 2026-11-09), cargo 1.100.0 (3acc79c0c 2026-11-05), default host x86_64-pc-windows-msvc.
**Toolchain (run):** rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05), host x86_64-pc-windows-gnu, linking via winlibs MinGW-w64 GCC 16.2.0 (x86_64-ucrt-posix-seh).
**Head under test:** `9b97793` (`9b97793f40f8c4dc083eb91202e5f5883532f5e3`), branch `hermes/hermes-u1-umbra-verify`.

## 1. Finding (as observed, unmodified): fresh clone does not link on this machine

First run, fresh clone, default toolchain, no setup:

- `cargo test --workspace` (debug) → exit 101. All four crates **compile**; every test binary **fails at the link step**.
- `cargo test --release --workspace` → exit 101. Same failure.
- `cargo run --release -p umbra-node` → exit 101. Same failure.

Exact linker errors (abridged; full log preserved):

```
error: linking with `link.exe` failed: exit code: 1
  = note: link: extra operand 'C:\Users\kyleb_ypppor6\umbra\target\release\build\umbra-node\886f63719d4088a0\out\umbra_node.umbra_node.cf6da4b7bd705966-cgu.0.rcgu.o'
          Try 'link --help' for more information.
  = note: link: missing operand after '\377\376'
  = note: you may need to install Visual Studio build tools with the "C++ build tools" workload
error: could not compile `umbra-core` (lib test) due to 1 previous error
error: could not compile `umbra-cuda` (lib test) due to 1 previous error
error: could not compile `umbra-midnight` (lib test) due to 1 previous error
error: could not compile `umbra-node` (bin "umbra-node") due to 1 previous error
```

**Root cause identified on this machine (environment, not code):** no MSVC toolchain is installed (no `cl.exe`, no Visual Studio). The only `link.exe` on `PATH` is Git for Windows' GNU-binutils `link` (`...\tools\git-2.56.1+1-win32-x64\usr\bin\link.exe`), which is what cargo's MSVC linker driver picked up — and it cannot consume MSVC-style arguments (hence the `extra operand` / UTF-16 BOM `\377\376` errors). Compilation (rustc → .o) succeeds; only the link step fails. This is a property of this machine's environment, not of the UMBRA code — the same command was verified passing on Muse's VM (21 passed at `f01a267`), and no source file needed any change.

Per the U1 rule, this is reported, not silently fixed. To make the verification meaningful (pass/fail + timings on this hardware, as the packet asks), a link environment was then provisioned. The provisioning history below is part of the finding: **this machine as delivered cannot build UMBRA at all, and no standard non-elevated installer path on it works.**

## 1b. Provisioning history (as observed, unmodified)

All attempts on 2026-12-01. Account: standard user, no elevation; C: has ~1.4 TB free.

| # | Attempt | Observed result |
|---|---|---|
| 1 | `winget install Microsoft.VisualStudio.2022.BuildTools` (admin workload) | exit 1602 (no applicable installation / elevation) |
| 2 | VS bootstrapper `--noAdmin --add Microsoft.VisualStudio.Workload.VCTools --passive` | exit 66, no install, no logs |
| 3 | VS bootstrapper (no `--noAdmin`) `--log` | exit 66, `vs-setup.log` never created |
| 4 | `winget install LLVM.LLVM --scope user` | "No applicable installer found" |
| 5 | `winsdksetup.exe /?` (Windows SDK 10.0.22621 bootstrapper) | GUI hung, no output; killed after 120 s |
| 6 | `winsdksetup.exe /features DesktopSDK /peruser /quiet /norestart` | launched; no SDK installed as of writing (no `C:\Program Files (x86)\Windows Kits\10\Include`) |

Extraction-tool dead ends (needed to pull the SDK import libs out of the ISO/MSIs without a system install):

- 7-zip SFX `7z2501.exe /S` → "Permission denied" / "requires elevation" (SFX self-extractors need admin on this machine, even for a user-scope target).
- `py7zr` on `7z2606-extra.7z` → `UnsupportedCompressionMethodError: BCJ2 filter is not supported` (partial extraction only; no `7z.exe` recovered).
- `winget install 7zip.7zip --scope user` → "No applicable installer found".
- `Mount-DiskImage` (the Windows SDK 10.0.22621 ISO, 1,171,963,904 bytes, label `KSDKWIN_MULFRE_EN-US_DV9`) **works** per-user, no elevation — ISO mounted at `E:`. The import libraries are inside `E:\Installers\Windows SDK Desktop Libs x64-x86_en-us.msi`, but no MSI/7z extractor is available on the machine (all paths above failed), so the MSI could not be opened.

Rust-toolchain dead end (checked, not assumed):

- `rustup toolchain install stable-x86_64-pc-windows-gnu` succeeded, but the toolchain does **not** ship Win32 import libraries: `lib/rustlib/x86_64-pc-windows-gnu/lib/` contains only `libstd-*.dll.a` (59 files, no `kernel32`, no `ws2_32`), and its `bin/` has no `rust-lld`. So the gnu toolchain alone cannot link a bare Win32 binary without an external C toolchain's import libs.

NuGet dead end:

- `Microsoft.Windows.SDK.Cpp` 10.0.22621.2428 (nupkg = zip, 158 MB) is the UWP/extension-SDK package: 10 `.lib` files, all `onecoreuap`/phone-family; **no `kernel32.lib`**. Not usable.

**Path in flight (self-contained, no elevation):** portable MinGW-w64 (winlibs GCC 16.2.0, x86_64-posix-seh, UCRT — ships the full Win32 GNU import-library set) paired with the already-installed `stable-x86_64-pc-windows-gnu` Rust toolchain. UMBRA is pure Rust (no C dependencies), so the gnu target is a faithful verification of the same code; the run table records which toolchain produced each line.

## 2. Run (post-provision)

Toolchain for all three steps: `cargo +stable-x86_64-pc-windows-gnu` (rustc 1.100.1), MinGW-w64 GCC 16.2.0 on `PATH` as the linker driver. Cold workspace (fresh `target/x86_64-pc-windows-gnu/`). Head `9b97793`.

| Step | Command | Mode | Result | Wall time |
|---|---|---|---|---|
| 1 | `cargo test --workspace` | debug | **PASS** — 26 passed, 0 failed (umbra-core 23, umbra-cuda 2, umbra-midnight 1, umbra-node 0; doc-tests 0), test time 0.66 s, compile 1.29 s | 3 s |
| 2 | `cargo test --release --workspace` | release | **PASS** — 26 passed, 0 failed (same split), test time 0.07 s, compile 1.63 s | 2 s |
| 3 | `cargo run --release -p umbra-node` | release demo | **PASS** — demo completed, both roundtrip verifications OK (output in §3) | <1 s (binary already built by step 2) |

Test-count note: 26 tests at `9b97793` (the LWE commit `9b97793` added 5 tests to the 21 present at `f01a267`, the cloud-VM reference point cited in the U1 packet).

## 3. Demo output

Exact stdout of step 3:

```
UMBRA Phase 1 demo — CPU reference only, no GPU, no security claim
params: N=1024, q=998244353, sigma=3.2, delta=499122176, backend=cpu-reference-ntt, selected=CpuReference (umbra-cuda is a stub)
commit: job=demo-silent-gavel-xor ring_degree=1024 ct_a commitment=0x992eece7e5aab552
settle: job=demo-silent-gavel-xor output commitment=0xcf0d729df243cc03 attestation="worker demo, backend cpu-reference-ntt"
bids: 76 XOR 92 -> decrypted 16 (expected 16)
noise: fresh max|e|=10, after add max|e|=18, decoding budget delta/2=249561088
demo OK: roundtrip verified, noise well under budget
lwe: n=512 bit4 0 XOR 1 -> decrypted 1 (expected 1) ; extracted RLWE constant bit -> 0 (expected 0)
demo OK: LWE roundtrip + sample extraction verified
```

GPU note (U1 is CPU-only by design): the demo self-identifies as `CPU reference only, no GPU, no security claim`; `umbra-cuda` is a stub at this head (its two tests assert exactly that — `phase1_never_claims_cuda`, `stub_matches_cpu_backend`). The RTX 3090 was not exercised; no CUDA toolkit is installed on this machine. That is the expected Phase-1 state, not a failure.

## 4. Conclusion

**PASS** — exactly as observed:

1. **The code is correct on this hardware.** All 26 tests pass in debug and release; the release demo runs to completion with both roundtrip verifications green. No source file needed any change. Timings: 3 s (debug suite, cold), 2 s (release suite, cold), <1 s (demo) on the i9-11900KF.
2. **The machine, as delivered, is not a buildable Rust environment** (finding 1): no MSVC toolchain, and every non-elevated install path probed (VS Build Tools via winget/bootstrapper, Windows SDK installer, LLVM via winget, 7-zip in three forms, NuGet SDK package, rustup gnu toolchain's bundled libs) failed or was missing the Win32 import libraries. The working setup is portable (rustup gnu toolchain + winlibs MinGW-w64 zip, both under the user profile, no elevation) — reproducible on a clean seat, but it is an environment provision, not a property of UMBRA.
3. **Recommendation for the seat (not a U1 defect):** install VS 2022 Build Tools with the "Desktop development with C++" workload (elevation required) or pre-bake the gnu toolchain + winlibs pair into the seat image, so the next packet does not re-pay this provisioning cost.
4. GPU lane is untested by design at this head — U2 (FHE backend eval on the 3090) is where the card comes in.
