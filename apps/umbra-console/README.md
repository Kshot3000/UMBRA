# UMBRA Eclipse Console — review 5/5

Available screens: compute, evidence, jobs, network, overview, posture, setup, tally. This is the complete five-layer review stack; hardware acceptance remains required.

# UMBRA Eclipse Console · Windows desktop

**Compute in the dark.** Operator GUI for the UMBRA research coprocessor. Credit: kshot.

**Review baseline:** UMBRA main `a152aa5` (2026-12-03). Not a production security claim or a networked Preview worker. Review with Muse on alien before merging or calling the native application verified.

## Windows launch

Prerequisites: Windows 10/11, .NET 8 SDK, the Microsoft Edge WebView2 runtime, Python 3, an UMBRA checkout. For the native CPU runner install Rust/Cargo in Windows; for GPU work use the same WSL2 distro/toolchain as the repo evidence. No wallet, secrets, deployment, proof-server credentials, Mainnet configuration or spending is supported.

From the root of a Windows checkout with this app folder:

```powershell
.\apps\umbra-console\Start-UMBRA.ps1 -Mode Native
```

For alien: the app and Rust source must also be present in the selected WSL2 checkout (same reviewed commit):

```powershell
.\apps\umbra-console\Start-UMBRA.ps1 -Mode WSL -Distro octanode -Repo /root/umbra
```

Replace the distro/path with the actual Linux checkout. WSL's normal localhost forwarding must reach the service bound to 127.0.0.1. Use `-Port 8766` if 8765 is occupied. The launcher builds/runs a real WinForms window (.NET 8, pinned Microsoft.Web.WebView2 SDK); the Python stdlib service launches Rust commands in the selected environment. It never exposes its execution API outside loopback. Closing the window requests graceful shutdown; if work is running the operator must confirm cancellation.

For desktop-independent GUI development:
```sh
python3 apps/umbra-console/server.py --repo . --no-browser
```
Open http://127.0.0.1:8765/ in a browser. This is a developer fallback, not a Windows native build.

## Why WebView2, not Tauri?

This deliberately thin Windows-only shell gives a native title bar/window, high-DPI rendering and a first-party modern WebView2 surface while retaining the project's existing Rust workspace and CUDA build. It avoids introducing a second Rust/Tauri runtime or npm build into the core workspace. The UI is static HTML/CSS/JS; the local Python stdlib service uses exactly named repo commands, never a general terminal or arbitrary shell. The WSL backend does not need a second GUI runtime. The wrapper is isolated under desktop/ and can later be replaced without rewriting workloads or adding FHE into the GUI process.

Reference: https://learn.microsoft.com/en-us/microsoft-edge/webview2/get-started/winforms

## Screens and semantics

- **Status:** actual NVIDIA telemetry (VRAM, utilization, temperature, watts, driver, host), the selected GPU UUID and the forced CUDA correctness probe result, not an inferred CUDA badge. Worker state is a local one-shot process, not a persistent service.
- **Tally:** LOCAL runs the actual `umbra-tally-demo` fixture; runner requires exit 0, expected 397 line, and completion marker. PREVIEW is clearly write-locked pending the desktop adapter.
- **Compute lab:** allowlisted Cargo workspace tests, native NTT and resident PBS, and standalone TFHE-rs latency/auction runs. Every requested GPU run first executes a forced bit-for-bit CUDA multiplication for that GPU; fail closed on an unavailable device. Timing output belongs to the selected execution host. CPU tests are explicit. Some upstream CUDA tests can internally skip without a device; a passed preflight is not a claim every possible GPU path was tested.
- **Job board:** no fabricated Preview jobs, receipts or transaction IDs. Start/stop the local fixture within the console; networked worker and Preview submit/settle are integration gates.
- **Security posture:** recorded completion statuses alongside the independent verifier's caveats; all parameter sets teaching-grade. Two-limb modeled target does not mean two-limb encryption or a system-wide security level.
- **Evidence:** historical accepted measurements only, with pinned links. Session evidence JSON includes host, source commit, tracked-change flag, selected device UUID, output and run history. Bounded 900-line / 2 MiB text tail per job; retain full logs separately on hardware for acceptance. Log line text is never inserted as HTML.

## Preview integration for Muse

Midnight Preview contract e500cb4ddd09a40711e1418af94452ef16d63a949a749727dc885deb12aed291; deployed at block 380588, settled at block 380617 with five committed inputs. The runner decrypted the settled output to exactly 397; independent verification (PR #40) checked the chain lifecycle, digests and the same contribution sum. The settle attestation is an attestation, not a proof. This console remains read-only until its own adapter is verified. Evidence: [deployment](https://github.com/Kshot3000/UMBRA/blob/main/docs/evidence/u6-preview.md) and [independent verification](https://github.com/Kshot3000/UMBRA/blob/main/docs/evidence/u6-preview-verification.md).

This GUI uses official Preview RPC read-only (system_chain, chain_getHeader, chain_getFinalizedHead) and checks chain identity. It does not query the indexer yet. Read-only chain health is not proof of deployment. Official endpoints: https://docs.midnight.network/relnotes/network.

For the verified Preview deployment, implement a separately reviewed service (contract source/ABI hash, chain identity + deployed address pinned, wallet-controlled signing, actual commit/settle receipt and finality, bounded synthetic values, matching canonical digest on both sides). Wire adapters to the locked PREVIEW/Jobs UI only after those gates. No Mainnet path. Never send Rust placeholder 64-bit hashes to the contract as production commitments.

Suggested interface: job ID, network, contract address, source commit, parameter ID/ring degree, state (draft, submitted, committed, computing, settled, finalized, failed), commit/settle tx hash, ciphertext commitment, worker identity, result commitment, attestation with permanent not-a-proof label, error. Use transaction receipts, not synthetic status values. No private key persistence in the GUI. Independent run with operator approval before enabling actual writes.

## Review and QA

From app directory:
```sh
python3 -m unittest discover -s tests -v
node --check web/app.js
python3 -m py_compile server.py
```

The Python tests exercise loopback routing/authorization, rejected unsafe operations, Preview chain identity, subprocess gate state with explicitly synthetic process fixtures and CUDA-preflight failure. They do NOT execute FHE. The Linux build environment lacks Cargo, CUDA and the Windows .NET/WebView2 runtime; Windows compilation and real GPU operation are unverified. Browser automation was attempted but Chromium binary was unavailable and download failed. No deployment or network write was attempted.

Muse on alien:
1. Build Windows shell in native and WSL modes. Verify viewport at 1440×960, 1280×800 and narrow window; keyboard focus, high DPI, motion pause, reduced motion, background/minimized behavior, host labels.
2. Compare live GPU cards/VRAM/driver against nvidia-smi; select each card by UUID; run the forced probe and verify exact equality. On device/config failure the result must say failure, with no silent CPU substitute.
3. Run CPU tally and check exact 397 and not-a-proof attestation. Validate cancellation, overlapping request rejection, and no leaked processes when closing.
4. Run CPU suite, CUDA suite, PBS and NTT once on each authorized card; capture full raw logs. Run the separate TFHE-rs benchmarks with correct environment, not mixed with native UMBRA results. Leave multi-card issue #19 to its separate protocol.
5. Test Preview RPC availability, then network failure: unavailable state, no fabricated hashes. Preview and jobs must remain write-locked until Muse's adapter is independently verified.
6. Cross-check security table against U5/threat-model evidence and Sol's remediation findings; preserve distinctions until re-verification. Report findings as review comments, not self-certification.

Do not merge or advertise this as Windows-verified until Muse independently passes the checks.
