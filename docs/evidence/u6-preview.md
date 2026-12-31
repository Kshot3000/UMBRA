# U6 live — umbra-tally deployed to Midnight Preview, tally settled and verified on-chain

Date: 2026-12-03. Network: Midnight **Preview** (testnet). This is the
deployment the U6 prototype evidence (`docs/evidence/u6.md`) stopped
short of: the hash-only job-board contract is deployed, the five
contribution commitments are posted, the job is settled, and the final
ledger state was read back through the Midnight-hosted Preview indexer
and checked field-by-field against the off-chain bridge manifest.

## Stack and conditions

- Contract: `contracts/umbra-tally.compact`, compiled with Compact
  0.36.1 / language 0.28 → 2 circuits (`commit`, `settle`).
  This is the **v1** contract as of commit `6ed4c38`; the file has
  since moved to v2 (roles + job lifecycle), which has not been
  redeployed. The per-input "bridge commitment" column below is the
  retired 64-bit placeholder; the bridge commitment is now the SHA-256
  column itself (a `umbra-midnight` test pins input #0 to it).
- Runner: `contracts/live-preview/run.mjs` — Midnight.js 5.0.1,
  Wallet SDK 2.0.1, Ledger 9, hosted Preview indexer + RPC, local
  proof server 9.0.2.
- Wallet: a dedicated UMBRA Preview wallet (not the Shade wallet, not
  the Dapps team wallet), seed held outside the repository.
  Unshielded address:
  `mn_addr_preview1majl659qmse9fk07g4d3jwxdhxjcenzx6d87ykqtfn2wrnpw4mvsfuenzv`
- The bridge execution was the CPU reference path
  (`backend=cpu-reference-ntt`, per the attestation below). This run
  claims **no GPU figure**.

## Funding and DUST

- Faucet: 5,000 tNIGHT, tx
  `00a3c84a6957d1243d136fcab705ea0fd889bf613f7b4f05ac6d5e1f2beaf5156c`
  (captcha-gated faucet request — a human step, by design).
- DUST registration tx:
  `004f73eccbf2327e8905216a9192b24d1865cba24967b5a89357da74d9eb5038b1`
  (first runner attempt; later attempts found the NIGHT already
  registered and one spendable DUST coin available).

## Deployment

- Contract address:
  `e500cb4ddd09a40711e1418af94452ef16d63a949a749727dc885deb12aed291`
- Deploy tx:
  `008bd8e4befddce825be04081f1f2aa074c4c819e6cef80607e87759d3773ac6e6`,
  block **380588**.

## Job and commitments

- Job label: `umbra-live-preview-tally-1`
- Job key (SHA-256 of the label):
  `3b8466d19445e68a7345fdedaf3e7f07610f5dab00074966106ef86b84d54536`
- params_id: `0x5a192a64c91b4e07`; ring degree: 1024.
- On-chain digests are SHA-256 over the bridge's serialised ciphertext
  bytes — the real hash the U6 evidence names for a deployment — not
  the bridge's 64-bit placeholder commitment, which stays off-chain
  wiring (both are listed per input).

| # | value | bridge commitment | ciphertext SHA-256 | tx | block |
|---|-------|-------------------|--------------------|----|-------|
| 0 | 76  | `0xfc8c37d09285ca4e` | `ded6309ac4558a56c8028722d5b1e6a5e2831d6ad8484d775ac278f3a9a769b2` | `00bc97fb1edd25d238ece08d47686de01ab0e68bd0edef00ec40427fef0346d1bb` | 380595 |
| 1 | 92  | `0x9a7655f4dcebab29` | `660177ac1e92683ee05fe72c15f79e4e86da69080e3eb37661d9bf21f7628cf4` | `00c547281b743652bb89747e69cbc9df36e9f2367bf4e9439854b61b108ec40dbd` | 380599 |
| 2 | 41  | `0x37934d16b8f19025` | `b1d230bef4cdd200b694d4311a0fc9f5d7faf6cbaa35d7d14e196c756bce625f` | `00ed4b8767467ead0a99273818de6f178b4e5c3a2a1fe7792b2646f2550675146c` | 380603 |
| 3 | 130 | `0x32a9ffb8e18040c1` | `04b8a6760494d7b286d1569a6e83feecad9507b23fbb17fdb7154bec3bbb309a` | `006bfdedd072a35fd97d58816d5335f6431b575a25aac2dcc66c5b71b285072163` | 380609 |
| 4 | 58  | `0x4c74624e0ecbd30b` | `6291dd3c14d79eca54ca0791cc74879bfd0c66eea7ba9626084ddc5fa1cfc161` | `00bb07f00be67a8b6b8f33ebefb70f1d5750fff805fcafac3e90dbf1a1a708106b` | 380613 |

The five bridge commitments reproduce the U6 off-chain demo
bit-for-bit.

## Settle

- Settle tx:
  `00cece8e8c141f554f8a3d656db610559db3ff386117b80c2c47ee4c5a63a692b2`,
  block **380617**.
- Output ciphertext SHA-256:
  `4b28b7cdf202784acd7cf70430a3aa103d47037985e564831a6ae6db2ba100be`
- Attestation SHA-256:
  `46ed79c426fc30bdc45395c4401ba83956dc3469b07575797684dcdddfd65e86`
- Attestation string (verbatim; it labels itself):
  `worker umbra-preview-worker; op=add; inputs=[0xfc8c37d09285ca4e,0x9a7655f4dcebab29,0x37934d16b8f19025,0x32a9ffb8e18040c1,0x4c74624e0ecbd30b]; params_id=0x5a192a64c91b4e07; backend=cpu-reference-ntt; commitment=placeholder-hash-not-a-proof; attestation-not-a-proof`
- Off-chain check: contributions 76 + 92 + 41 + 130 + 58 = **397**;
  the bridge run's settled output decrypts to exactly **397**
  (manifest `decryptedTotal`), matching the U6 demo.

## Indexer verification — PASS

After the settle landed, the runner read the contract state through
the hosted Preview indexer and asserted, against the manifest:

- the job is in the `settled` set;
- `inputCounts` for the job is exactly 5;
- `jobParams` = `0x5a192a64c91b4e07` and `jobRingDegrees` = 1024;
- all five ciphertext SHA-256 digests are members of the on-chain
  `commitments` set;
- `outputs` for the job equals the manifest output digest;
- `attestationDigests` for the job equals the manifest attestation
  digest.

Result: `verified: true`, run finished 2026-12-03T13:18:19Z. (The
indexer state read did not carry a block-height field, so no
"verified at block" figure is recorded; the read was taken after
settle block 380617 was finalised by the wallet.)

## Run history (honest record)

Four runner attempts; the first three failed on harness/infrastructure
issues, none on-chain:

1. DUST registration completed (tx above), then deploy failed:
   `CompiledContract` was built without `withWitnesses(...)`, so the
   generated Contract constructor rejected the missing witnesses
   argument. Fixed by passing `withWitnesses({})` (the contract
   declares no witnesses).
2. Interrupted during wallet sync by a host service restart, which
   also stopped the local proof server (relaunched; answers 9.0.2).
3. Completed sync and the registration check, then crashed on a TDZ
   bug in the runner's own `waitForState` helper (the wallet state
   observable emitted synchronously during `subscribe()`, before the
   subscription handle was assigned). Fixed by guarding the
   unsubscribe path.
4. Completed end to end: deploy → 5 commits → settle → indexer
   verification, all as recorded above.

Both fixes are in this PR's diff to `contracts/live-preview/run.mjs`.

## Limits

- Hash-only job board: the contract stores caller-supplied digests;
  it does not and cannot check the hashes itself.
- The worker attestation is an attestation, **not a proof** of
  correct evaluation — verifiable execution remains future work,
  exactly as `docs/ROADMAP.md` Phase 4 states.
- Testnet only. Nothing here is a mainnet deployment or a production
  claim.
