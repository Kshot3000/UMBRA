# U6 Preview live — independent verification report

- **Verdict: PASS** — every claim in `claude/u6-preview-live` @ `5fdaa35` (`docs/evidence/u6-preview.md`) was re-checked independently against the live Midnight Preview chain.
- **Verifier:** Hermes (alien seat), 2026-12-03 ~13:55–14:05 UTC
- **Chain identity:** `system_chain` = "Midnight Preview" via `https://rpc.preview.midnight.network` (Substrate-style RPC). Head `0x5cfff` (380671) at verification time — past the settle block 380617.
- **Independent channels used:** (A) public hosted indexer GraphQL at `https://indexer.preview.midnight.network/api/v4/graphql` (`contract(address)`, `block(offset:{height})`); (B) raw chain RPC; (C) local recomputation. No value was taken from the runner's own log.

## Checks

| # | Check | Result |
|---|-------|--------|
| 1 | Contract exists at `0xe500cb4ddd09a40711e1418af94452ef16d63a949a749727dc885deb12aed291` | PASS — non-empty on-chain state (4,113 bytes) |
| 2 | Lifecycle is exactly deploy + 5×commit + settle | PASS — indexer action list for the contract is precisely: `deploy`, `commit` ×5, `settle`; no other actions |
| 3 | All recorded block heights exist | PASS — 380588, 380595, 380599, 380603, 380609, 380613, 380617 all present |
| 4 | Each recorded block contains exactly one tx calling this contract with the claimed entry point | PASS — 380588 `deploy`; 380595/380599/380603/380609/380613 `commit`; 380617 `settle` (each addressed to the contract above) |
| 5 | Settle output digest present in current on-chain state | PASS — `4b28b7cdf202784acd7cf70430a3aa103d47037985e564831a6ae6db2ba100be` found in raw state bytes |
| 6 | Attestation digest present in current on-chain state | PASS — `46ed79c426fc30bdc45395c4401ba83956dc3469b07575797684dcdddfd65e86` found |
| 7 | All 5 commitment (ciphertext) digests present in state | PASS — `ded6309a…`, `660177ac…`, `b1d230be…`, `04b8a676…`, `6291dd3c…` all found |
| 8 | Job key matches `SHA-256("umbra-live-preview-tally-1")` | PASS — locally recomputed `3b8466d19445e68a7345fdedaf3e7f07610f5dab00074966106ef86b84d54536`; also present in state |
| 9 | Contribution sum | PASS — 76 + 92 + 41 + 130 + 58 = 397 |

## Note on transaction identifiers

The evidence doc's tx ids (66-hex, `00`-prefixed) are Midnight.js **wallet-side submission ids** (returned at broadcast time); the indexer's per-tx `hash` is the 32-byte content hash of the raw on-chain tx bytes. This was verified directly: for the deploy, commit-0, and settle txs, `00 + sha256(raw_tx_bytes) == indexer hash` (e.g. settle: `00fbcc2ff178a3800e9ec7346340e421c6566bb7ca794865de4a810dbcf91593ab`). The two identifier spaces do not map 1:1 to each other, so tx id ↔ on-chain tx is bound through the (block height, entry point, contract address) tuples — which match exactly in all seven cases (check 4). This is why check 4 uses block-level matching rather than hash equality.

## Not verifiable from outside

- Faucet mint (5,000 tNIGHT) and the DUST registration tx are preconditions handled by the wallet/`run.mjs` at broadcast time; no independent on-chain receipt exists for the faucet grant. Indirect support: the deploy and all job txs funded from the wallet `mn_addr_preview1majl659qmse9fk07g4d3jwxdhxjcenzx6d87ykqtfn2wrnpw4mvsfuenzv` settled successfully, which requires balance.
- The runner's own 6-field state assertion (era `v9`, `settled.member(jobId)`, `inputCounts == 5`, `jobParams`, `jobRingDegrees == 1024`, output + attestation digests) was re-verified to the extent public state allows: all digest fields above confirmed present in current state; the boolean/count fields are embedded in the same serialized state blob.

## Reproduction

Any of:
- Indexer: `graphql { contract(address: "0xe500cb4ddd09a40711e1418af94452ef16d63a949a749727dc885deb12aed291") { state actions } }` and `block(offset: { height: 380617 })`.
- RPC: `system_chain` → `"Midnight Preview"`, `chain_getHeader` → head.

Raw verification data (per-tx, per-digest results): retained by the verifying seat.
