# UMBRA Veil

Two untrusted machines do the heaviest steps of a Midnight proof. Each of them
receives only random numbers. The prover is Midnight's released one,
unmodified, and so are the proof and the verifier.

**[Make a proof and turn the helpers against you](https://umbra.kshot.tech/veil/).**

Status: research prototype. Nobody outside the project has reviewed it. Labels
below: **Measured** has a log, **Cited** has a source, **Gap** is missing.

## Why

A Midnight proof has to be made from the private data itself. So the Midnight
Foundation does not recommend a proof server on any other machine outside a
trusted execution environment, a TEE
([docs](https://docs.midnight.network/guides/local-proving), **Cited**).
Consumer graphics cards have no TEE. That leaves the community's gaming
PCs with nothing to offer anyone but their owner, although GPU provers for
Midnight exist ([midnight-zk #667](https://github.com/midnightntwrk/midnight-zk/pull/667),
[Loki](https://github.com/CharlesHoskinson/loki),
[spike-gpu-prover](https://github.com/shieldedtech/spike-gpu-prover)). Those make
proving faster on a machine you trust. Veil is about machines you don't.

[MPS-0004](https://github.com/midnightntwrk/midnight-improvement-proposals/blob/main/mps/mps-0004-trusted-proof-serving.md),
Midnight's problem statement on proof serving, calls proving "infeasible in
WASM on mobile browsers". It sets aside proving jointly among servers (MPC) as
orders of magnitude too slow. Veil hands out only the steps that need no
conversation between the servers, which avoids that cost and limits the gain.

Veil does not replace the TEE server. A 32-core server makes a ZSwap spend
proof in about 190 ms (MPS-0004, **Cited**), and Veil cannot come near that.
It is for whoever does not want to trust a hardware vendor and a cloud.

## How

A proof contains 26 commitments in the circuit measured below. A commitment is a linear
map of secret numbers over public points, `C(s) = Σ sᵢ·Gᵢ`. So

    C(s) = C(r) + C(s − r)    for any r

The prover draws a fresh random `r` for each commitment, sends the first helper the
32-byte seed of `r`, sends the second one `s − r`, and adds the two points
that come back. Everything else stays on the prover's device.

**Two helpers** (`Help::Two`) must not pool what they receive. **One helper**
(`Help::One`) needs no such promise: the prover computes `C(r)` itself
beforehand, for instance while a phone is charging. That moves work to an idle
time and saves none. Each prepared mask is used once. The type that holds it
cannot be copied.

**Only some steps go out.** About half of the commitments are to columns of
bits and small numbers, which are nearly free to compute, and masked ones would be
full-size. Which steps go is decided once per circuit with a sample witness,
never from the secret at hand, because the choice would say something about it.

**A wrong answer is caught.** The device checks the finished proof with
Midnight's verifier before releasing it. If that fails, one random combination
of everything a helper was asked shows which one lied. If a helper
disappears, the device does the step itself.

**The links outlast a recording.** Whoever records the traffic to both helpers
holds both halves. So the connections are TLS 1.3 and accept only the hybrid
X25519MLKEM768 key exchange. A helper is known by its certificate's
fingerprint.

**Browsers connect too,** over WebTransport on the same port number. It lets a
page name a certificate by fingerprint, so a helper at home needs no domain
name. The prover waits for answers with JavaScript Promise Integration. Both
are recent: we have tested Chrome and Chromium on Linux only.

A helper waits up to 5 minutes for the next request, because a slow device computes
its own share in between. Bytes that are on their way must arrive within 20 seconds.

## Why a helper learns nothing

*First helper.* It gets seeds drawn independently of the secret.

*Second helper.* It gets `s − r` with `r` from ChaCha20. Telling that from
uniformly random numbers means breaking ChaCha20.

*Later.* The commitments `C(s)` are in the published proof anyway, so a helper
that sees the proof as well can work out the other helper's answer and gains
nothing.

*Lying to learn.* A helper picks its error without knowing the secret, and any
error at all makes the proof invalid. So whether a proof is abandoned depends
on the error alone. No other value from a spoilt proof leaves the device
except under fresh masks. We checked this because
[DFS](https://www.usenix.org/conference/usenixsecurity25/presentation/hu-yuncong)
(USENIX Security 2025) reports a security flaw in EOS, an earlier scheme for
private delegation. We have not read the details of that flaw. **Gap.**

This is an argument, not a machine-checked proof (**Gap**).

## Numbers

From 2027-01-01, and the wallet circuit from 2027-01-02. Logs and commands: [`evidence/veil.md`](evidence/veil.md).

**The prover's own work** (**Measured**, a SHA-256 preimage circuit, median of 3):

| Where | Rows | Alone | With help | Steps handed out | Upload |
|---|---:|---:|---:|---:|---:|
| WebAssembly, 1 thread, as in a browser | 8,192 | 12.7 s | 5.1 s | 12 of 26 | 3.1 MB |
| Native, 4 threads | 8,192 | 1.14 s | 0.69 s | 12 of 26 | 3.1 MB |
| Native, 4 threads | 32,768 | 3.87 s | 2.40 s | 13 of 26 | 13.6 MB |

**A whole proof on the clock** (**Measured**, 8,192 rows, two RTX 3090s with one
helper each, a simulated home connection with 40 ms round trips, TLS included,
median of 3):

| Prover, one thread | Upload | Alone | With help | |
|---|---:|---:|---:|---:|
| WebAssembly | 50 Mbit/s | 10.4 s | 5.7 s | 1.8 times as fast |
| WebAssembly | 20 Mbit/s | 11.9 s | 6.8 s | 1.8 times as fast |
| WebAssembly in Chromium, on a busier PC | 50 Mbit/s | 11.0 s | 6.7 s | 1.7 times as fast |
| Native | 50 Mbit/s | 0.98 s | 1.87 s | 1.9 times slower |

**Spending a private coin** (**Measured**, Midnight's own circuit from
`midnight-zswap` 9.0.1, 32,768 rows, in Chromium, two RTX 3090s, 50 Mbit/s up,
40 ms round trips, median of 3):

| | Alone | With help | |
|---|---:|---:|---:|
| One thread, on a PC whose processor was 90 to 100 % busy | 131.0 s | 69.5 s | 1.9 times as fast |

Read the ratio, not the seconds. On the same PC with less else running, one
proof alone took 65 s, and one with help 41 s, 1.6 times as fast. A quiet PC has
not been measured (**Gap**). The coin is made up, the public points are test ones, and the circuit is
compiled for the 0.8 prover, while the live network's keys are for the older 0.7.
The time covers the proof, not preparing its inputs. Midnight has also shown a
prover that uses several threads in a browser. Against that one, help would save less.

So this is for provers that run as WebAssembly. Native code on the same PC is ten
times faster to begin with, and then the connection costs more than the help
saves. Phones have not been measured (**Gap**).

**Estimate** from the first row: WebAssembly breaks even near 5 Mbit/s up, and an
infinitely fast network and helper would make it 2.4 times as fast.

**A helper's answer** (**Measured**, one multi-scalar multiplication of random
numbers, median of 9 calls, range over 3 runs, card shared with other programs):

| Numbers | RTX 3090 | i9-11900KF, 6 cores | |
|---:|---:|---:|---:|
| 8,192 | 5.6 to 14.4 ms | 22.8 to 25.8 ms | 1.8 to 4.6 times |
| 32,768 | 6.9 to 9.9 ms | 70.7 to 92.1 ms | 7 to 13 times |
| 131,072 | 15.3 to 17.6 ms | 265 to 347 ms | 17 to 22 times |

Every GPU answer was equal to the CPU's. At the smallest size a card answers
all 12 steps of a proof in about 0.08 s, so one could serve many wallets. How many
has not been measured.

## Limits

- **The gain has a ceiling.** What stays on the device is the witness, the
  transforms, the quotient and the last two commitments. The released prover has no opening for
  those two. With one, as in the accelerator hooks that spike-gpu-prover
  uses, they could go out as well.
- **It needs bandwidth.** 32 bytes for each number sent. A native
  prover on an ordinary connection is better off alone.
- **The two helpers must not work together,** and the software cannot check
  that they don't. The one-helper mode is the answer where that is not good enough.
- **A helper learns** the circuit's size, the number of heavy steps, the time
  and the prover's network address. The number and sizes of the steps can identify the contract.
- **The demo page still runs its helpers inside itself.** Proving with remote
  helpers works in a test page (`veil/browser/`), and only where the browser has
  WebTransport and JavaScript Promise Integration. No phone has been
  tested. **Gap.**
- **A helper must be reachable.** One behind a home router needs an open port,
  and nothing here helps with that. **Gap.** Its certificate lasts 13 days,
  because browsers allow at most 14. After that it needs a restart and has a new
  fingerprint.
- **No payment, discovery or limits per user.** Nothing yet pays a helper or
  finds one. **Gap.**
- **Two circuits measured,** a SHA-256 preimage and Midnight's coin spend, the
  latter only on a busy PC. No whole wallet transaction has been. **Gap.**
- **Not post-quantum as a whole.** Masks and links are meant to hold. Midnight's
  proofs rest on a pairing curve, which a quantum computer would break.
- **Side channels** on the prover's device are those of the released prover,
  and the masking adds no protection against them.

## Not new

Splitting a proof's work between servers that do not collude is established:
[EOS](https://www.usenix.org/conference/usenixsecurity23/presentation/chiesa)
(2023), DFS (2025) and [Siniel](https://www.ndss-symposium.org/wp-content/uploads/2025-152-paper.pdf)
(2025) hand out more of it than this does, and [ePrint 2025/2113](https://eprint.iacr.org/2025/2113)
needs only one server. We found no other implementation for Midnight, which is
not proof that there is none.

## Run it

```sh
cd veil
cargo test --release                                        # honest, lying, leaving and snooping helpers
cargo run --release --example measure -- 13 24              # what help saves on this machine
cargo run --release --features cuda --example helper_bench -- 13 15 17   # needs nvcc

# A whole proof over a slow link: 50 Mbit/s up, 40 ms round trips, 3 pairs of proofs
cargo build --release --examples --bins
target/release/examples/end_to_end target/release/umbra-helper 50 40 target/release/examples/remote_prover 13 24 3

# The same in a real browser. Needs Playwright
CC_wasm32_wasip1=clang CFLAGS_wasm32_wasip1=--target=wasm32 \
  cargo build --release --no-default-features --target wasm32-wasip1 --example browser_prover
node ../scripts/test_veil_browser.mjs target/release/umbra-helper target/release/examples/test_points \
  target/wasm32-wasip1/release/examples/browser_prover.wasm 50 40 3

# Lend this machine (add --features cuda for an NVIDIA card)
cargo run --release --bin umbra-helper -- 0.0.0.0:7300 points.srs

# The page
scripts/build_veil_page.sh && node scripts/test_veil_page.mjs      # from the repository root
python3 -m http.server -d docs                                     # then open /veil/
```
