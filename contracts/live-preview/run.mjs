// UMBRA — live Preview (testnet) deployment + tally run (U6 live).
//
// Deploys contracts/umbra-tally.compact (v2: roles + job lifecycle) to
// Midnight Preview, opens the job as its requester with this run's
// worker key and an input cap of 5, posts the five contribution
// commitments produced by the off-chain bridge run (crates/umbra-node's
// umbra-tally-live driver; manifest JSON) — the fifth closes the job —
// settles it as the assigned worker, and verifies the final ledger
// state through the Midnight-hosted Preview indexer.
//
// The on-chain digests are SHA-256 over the bridge's serialised
// ciphertext bytes (ciphertext_bytes), which is now also the bridge's
// own commitment — there is no separate placeholder hash any more. The
// on-chain job key is SHA-256 of the bridge job label.
//
// Role secret: the contract's `localSecretKey` witness is answered from
// this run's private state, a 32-byte secret derived from the wallet
// seed with a domain-separated SHA-256. It never leaves this process;
// only the requester/worker keys derived from it in-circuit are public.
// This single runner plays both roles; the contract's domain-separated
// key derivation keeps the two keys distinct.
//
// The v1 contract that docs/evidence/u6-preview.md records was deployed
// from commit 6ed4c38; this runner targets v2 and has not been run
// against Preview yet.
//
// Wallet: a DEDICATED UMBRA Preview testnet wallet, rebuilt from its
// seed. The seed is read from the JSON file named by UMBRA_SEED_FILE
// ({"seed": "<hex>"}), which must live OUTSIDE this repository. The
// seed never appears in logs, results, or git. Funding is one Preview
// faucet request (5,000 tNIGHT) to this wallet's unshielded address;
// the faucet is captcha-gated, so funding is a human step — this
// runner waits for the balance and exits with status NOT_FUNDED if it
// never arrives.
//
// Versions (project matrix): Compact 0.36.1 / language 0.28,
// Midnight.js 5.0.1, Wallet SDK 2.0.1, proof server 9.0.2 (local),
// indexer 4.4.101 (Midnight-hosted, Preview), Ledger 9.
//
// Modes:
//   node run.mjs                  full run (deploy -> commits -> settle -> verify)
//   node run.mjs --address-only   build the wallet, print its addresses, exit

import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import pino from 'pino';
import WebSocket from 'ws';
import HttpsProxyAgentModule from 'https-proxy-agent';
const HttpsProxyAgent = HttpsProxyAgentModule.HttpsProxyAgent ?? HttpsProxyAgentModule.default ?? HttpsProxyAgentModule;

// This sandbox reaches the internet only through an HTTP egress proxy
// (HTTPS_PROXY). The `ws` package ignores proxy env vars, so a direct
// wss:// connection dies on TLS. Route WebSocket connections through
// the proxy when one is configured; with no proxy env this is exactly
// the stock behaviour.
const proxyUrl = process.env.HTTPS_PROXY ?? process.env.https_proxy;
if (proxyUrl) {
  const agent = new HttpsProxyAgent(proxyUrl);
  class ProxiedWebSocket extends WebSocket {
    constructor(url, protocols, options) {
      super(url, protocols, { ...(options ?? {}), agent });
    }
  }
  globalThis.WebSocket = ProxiedWebSocket;
} else {
  globalThis.WebSocket = WebSocket; // GraphQL subscriptions in Node.
}

import { CompiledContract } from '@midnight-ntwrk/midnight-js-protocol/v9/compact-js';
import { ContractState } from '@midnight-ntwrk/midnight-js-protocol/v9/compact-runtime';
import { deployContract } from '@midnight-ntwrk/midnight-js-contracts';
import { httpClientProofProvider } from '@midnight-ntwrk/midnight-js-http-client-proof-provider';
import { indexerPublicDataProvider } from '@midnight-ntwrk/midnight-js-indexer-public-data-provider';
import { levelPrivateStateProvider } from '@midnight-ntwrk/midnight-js-level-private-state-provider';
import { NodeZkConfigProvider } from '@midnight-ntwrk/midnight-js-node-zk-config-provider';
import { FluentWalletBuilder, MidnightWalletProvider, logger as testkitLogger } from '@midnight-ntwrk/testkit-js';
import { isInsufficientDustForFeeError } from '@midnightntwrk/wallet-sdk';
import { Contract, JobState, ledger, pureCircuits } from '../managed/umbra-tally/contract/index.js';

testkitLogger.level = 'warn';

const here = path.dirname(fileURLToPath(import.meta.url));
const zkConfigPath = path.resolve(here, '..', 'managed', 'umbra-tally');

const CONFIG = {
  networkId: 'preview',
  indexer: 'https://indexer.preview.midnight.network/api/v4/graphql',
  indexerWS: 'wss://indexer.preview.midnight.network/api/v4/graphql/ws',
  node: 'https://rpc.preview.midnight.network',
  nodeWS: 'wss://rpc.preview.midnight.network',
  proofServer: process.env.MIDNIGHT_PROOF_SERVER ?? 'http://127.0.0.1:6300',
  faucet: 'https://midnight-tmnight-preview.nethermind.dev/',
};

const FUND_WAIT_MS = Number(process.env.UMBRA_FUND_WAIT_MS ?? 20 * 60_000);
const DUST_WAIT_MS = Number(process.env.UMBRA_DUST_WAIT_MS ?? 60 * 60_000);
const log = (msg) => console.log(`[${new Date().toISOString()}] ${msg}`);
const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
const unhex = (s) => new Uint8Array(Buffer.from(s, 'hex'));
const timed = async (label, fn) => {
  const t0 = performance.now();
  const out = await fn();
  const ms = Math.round(performance.now() - t0);
  log(`${label}: ${ms} ms`);
  return { out, ms };
};

const resultsPath = process.env.UMBRA_RESULTS ?? path.join(here, 'live-run-results.json');
const results = { network: 'preview (testnet)', startedAt: new Date().toISOString(), steps: {} };
const saveResults = () => writeFileSync(resultsPath, JSON.stringify(results, null, 2));

// Fail fast on a split compact-runtime: two physical copies mean two
// WASM instantiations and deploy dies late. By construction both the
// compiled contract and this runner resolve the single install at
// contracts/node_modules; the guard stays as a tripwire.
{
  const fromContract = createRequire(path.resolve(zkConfigPath, 'contract', 'index.js'));
  const fromRunner = createRequire(import.meta.url);
  const { realpathSync } = await import('node:fs');
  const contractCopy = realpathSync(fromContract.resolve('@midnight-ntwrk/compact-runtime'));
  const runnerCopy = realpathSync(fromRunner.resolve('@midnight-ntwrk/compact-runtime'));
  if (contractCopy !== runnerCopy) {
    throw new Error(
      `Split @midnight-ntwrk/compact-runtime detected.\n  contract resolves: ${contractCopy}\n  runner resolves:   ${runnerCopy}`,
    );
  }
}

// Fail fast on a dead proof server: probe /version up front.
{
  let version = null;
  try {
    const res = await fetch(`${CONFIG.proofServer}/version`, { signal: AbortSignal.timeout(10_000) });
    if (res.ok) version = (await res.text()).trim();
  } catch {
    version = null;
  }
  if (version !== '9.0.2') {
    throw new Error(`Proof server preflight failed — expected 9.0.2 at ${CONFIG.proofServer}/version, got ${version ?? 'no response'}`);
  }
  log(`proof server preflight: ${CONFIG.proofServer} reports 9.0.2`);
}

// The one witness: hand the circuit this run's role secret from private
// state. Witness results are not trusted by the contract — it only
// compares keys DERIVED from them in-circuit against the ledger.
const witnesses = {
  localSecretKey: ({ privateState }) => [privateState, privateState.secretKey],
};

const CompiledTally = CompiledContract.make('UmbraTally', Contract).pipe(
  CompiledContract.withWitnesses(witnesses),
  CompiledContract.withCompiledFileAssets(zkConfigPath),
);

let roleSecret = null;

async function buildWallet() {
  const seedFile = process.env.UMBRA_SEED_FILE;
  if (!seedFile) throw new Error('UMBRA_SEED_FILE is not set (path to {"seed": hex} outside the repo)');
  const { seed } = JSON.parse(readFileSync(seedFile, 'utf8'));
  if (!/^[0-9a-f]{64}$/i.test(seed ?? '')) throw new Error('seed file does not contain a 32-byte hex seed');
  // Contract role secret, domain-separated from the wallet keys.
  roleSecret = new Uint8Array(
    createHash('sha256').update('umbra:tally:role-secret:v2').update(Buffer.from(seed, 'hex')).digest(),
  );
  const env = {
    walletNetworkId: CONFIG.networkId,
    networkId: CONFIG.networkId,
    indexer: CONFIG.indexer,
    indexerWS: CONFIG.indexerWS,
    node: CONFIG.node,
    nodeWS: CONFIG.nodeWS,
    faucet: CONFIG.faucet,
    proofServer: CONFIG.proofServer,
  };
  const builder = FluentWalletBuilder.forEnvironment(env).withSeed(seed);
  // Start the DUST wallet at the Ledger 9 fork instead of replaying the
  // emptied Ledger 8 DUST history (the examples harness does the same).
  builder.config.skipLedgerV8DustHistory = true;
  const built = await builder.buildWithoutStarting();
  return { env, built };
}

if (process.argv.includes('--address-only')) {
  const { built } = await buildWallet();
  console.log(JSON.stringify({
    unshieldedAddress: String(built.keystore.getBech32Address()),
    faucet: CONFIG.faucet,
  }, null, 2));
  process.exit(0);
}

async function main() {
  const manifestPath = process.env.UMBRA_MANIFEST ?? path.join(here, 'tally-manifest.json');
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
  if (manifest.decryptedTotal !== 397 || manifest.expectedTotal !== 397) {
    throw new Error(`manifest total check failed: expected/decrypted 397, got ${manifest.expectedTotal}/${manifest.decryptedTotal}`);
  }
  results.jobLabel = manifest.jobLabel;
  results.jobIdSha256 = manifest.jobIdSha256;
  results.paramsIdHex = manifest.paramsIdHex;
  const jobId = unhex(manifest.jobIdSha256);
  const paramsId = BigInt(manifest.paramsIdHex);
  const ringDegree = BigInt(manifest.ringDegree);
  const inputCap = BigInt(manifest.inputCap);
  if (inputCap !== BigInt(manifest.commits.length)) {
    throw new Error(`manifest inputCap ${inputCap} != ${manifest.commits.length} commits`);
  }

  const { env, built } = await buildWallet();
  const logger = pino({ level: 'warn' });
  const provider = await MidnightWalletProvider.withWallet(logger, env, built.wallet, built.seeds, built.keystore);
  await provider.start(false);
  const wallet = provider.wallet;
  const facade = built.wallet;
  results.walletUnshieldedAddress = String(built.keystore.getBech32Address());
  log(`wallet restored: ${results.walletUnshieldedAddress}`);
  saveResults();

  // --- Funding wait -------------------------------------------------
  // Resolves with the synced state once NIGHT > 0; rejects on timeout
  // so the caller can record the NOT_FUNDED gap precisely.
  const waitForState = (predicate, timeoutMs, label) =>
    new Promise((resolve, reject) => {
      // The wallet state observable can emit synchronously during
      // subscribe() when state is already available; guard every
      // unsubscribe through `settled`/`sub` so an early emission cannot
      // hit a TDZ on the subscription handle.
      let sub = null;
      let settled = false;
      const finish = (fn, val) => {
        if (settled) return;
        settled = true;
        clearTimeout(deadline);
        if (sub) sub.unsubscribe();
        fn(val);
      };
      const deadline = setTimeout(() => {
        finish(reject, new Error(`${label}: condition not met within ${timeoutMs} ms`));
      }, timeoutMs);
      let lastLog = 0;
      sub = wallet.state().subscribe({
        next: (s) => {
          const now = Date.now();
          if (now - lastLog > 30_000) {
            lastLog = now;
            const night = s?.unshielded?.balances?.['0'.repeat(64)] ?? 0n;
            log(
              `sync: NIGHT=${night} dustCoins=${s?.dust?.availableCoins?.length ?? 0} ` +
              `dustIndex=${s?.dust?.progress?.appliedIndex}/${s?.dust?.progress?.highestRelevantWalletIndex}`,
            );
          }
          if (predicate(s)) {
            finish(resolve, s);
          }
        },
        error: (e) => {
          finish(reject, e);
        },
      });
      if (settled && sub) sub.unsubscribe();
    });

  try {
    const { ms } = await timed('wallet sync + funding wait', () =>
      waitForState((s) => (s?.unshielded?.balances?.['0'.repeat(64)] ?? 0n) > 0n, FUND_WAIT_MS, 'funding wait'));
    results.steps.syncAndFundingWaitMs = ms;
  } catch (e) {
    results.status = 'NOT_FUNDED';
    results.fundingGap = `wallet holds no tNIGHT after ${FUND_WAIT_MS} ms — one faucet request (5,000 tNIGHT) to ${results.walletUnshieldedAddress} at ${CONFIG.faucet} is required (captcha-gated, human step)`;
    saveResults();
    console.error(`RUN_NOT_FUNDED: ${results.fundingGap}`);
    await provider.stop();
    process.exit(2);
  }
  log('wallet funded and synced');

  // --- DUST registration ---------------------------------------------
  {
    const state = await facade.waitForSyncedState();
    const unregistered = state.unshielded.availableCoins.filter(
      (c) => c.meta?.registeredForDustGeneration !== true,
    );
    if (unregistered.length === 0) {
      log('DUST registration: all NIGHT already registered');
      results.dustRegistration = 'already-registered';
    } else {
      log(`DUST registration: registering ${unregistered.length} NIGHT UTXO(s)`);
      const register = () =>
        facade.registerNightUtxosForDustGeneration(
          unregistered,
          built.keystore.getPublicKey(),
          async (payload) => built.keystore.signData(payload),
        );
      let recipe;
      for (let attempt = 1; ; attempt++) {
        try {
          recipe = await register();
          break;
        } catch (error) {
          if (!isInsufficientDustForFeeError(error) || error.estimate?._tag !== 'Reachable' || attempt > 40) throw error;
          const timeoutMs = Number(error.estimate.seconds) * 1000 + 60_000;
          log(`DUST registration: generated DUST short of the fee; waiting ~${Math.round(timeoutMs / 1000)} s (attempt ${attempt})`);
          await facade.waitForGeneratedDust(unregistered, error.fee, { timeoutMs });
        }
      }
      const finalized = await facade.finalizeRecipe(recipe);
      const { out: regTx, ms } = await timed('DUST registration submit', () => facade.submitTransaction(finalized));
      results.steps.dustRegistrationMs = ms;
      results.dustRegistrationTxId = String(regTx);
      results.dustRegistration = 'registered';
      log(`DUST registration submitted: ${results.dustRegistrationTxId}`);
      saveResults();
    }
  }

  // --- Spendable DUST wait -------------------------------------------
  {
    const { ms } = await timed('spendable DUST wait', () =>
      waitForState((s) => (s?.dust?.availableCoins?.length ?? 0) >= 1, DUST_WAIT_MS, 'spendable DUST wait'));
    results.steps.spendableDustWaitMs = ms;
  }
  log('spendable DUST available');

  // --- Providers -------------------------------------------------------
  const zkConfigProvider = new NodeZkConfigProvider(zkConfigPath);
  const providers = {
    privateStateProvider: levelPrivateStateProvider({
      privateStateStoreName: 'umbra-tally-live-preview',
      privateStoragePasswordProvider: () => 'Umbra-Tally-Live-Preview-2026-local',
      accountId: provider.getCoinPublicKey(),
    }),
    publicDataProvider: indexerPublicDataProvider(CONFIG.indexer, CONFIG.indexerWS),
    zkConfigProvider,
    proofProvider: httpClientProofProvider(CONFIG.proofServer, zkConfigProvider),
    walletProvider: provider,
    midnightProvider: provider,
    config: { networkId: CONFIG.networkId, ttlSeconds: 3600 },
  };

  // --- Deploy ------------------------------------------------------------
  const { out: deployed, ms: deployMs } = await timed('deploy', () =>
    deployContract(providers, {
      compiledContract: CompiledTally,
      privateStateId: 'umbra-tally-live',
      initialPrivateState: { secretKey: roleSecret },
    }),
  );
  results.steps.deployMs = deployMs;
  results.contractAddress = deployed.deployTxData.public.contractAddress;
  results.deployTxId = deployed.deployTxData.public.txId;
  results.deployBlockHeight = String(deployed.deployTxData.public.blockHeight);
  log(`deployed: ${results.contractAddress} tx=${results.deployTxId} block=${results.deployBlockHeight}`);
  saveResults();

  // --- Open the job (requester) ----------------------------------------------
  const workerPk = pureCircuits.workerKey(roleSecret);
  results.workerKey = hex(workerPk);
  {
    const { out: tx, ms } = await timed('openJob', () =>
      deployed.callTx.openJob(jobId, ringDegree, paramsId, inputCap, workerPk, false));
    results.steps.openJobMs = ms;
    results.openJobTxId = tx.public.txId;
    results.openJobBlockHeight = String(tx.public.blockHeight);
    log(`job opened: tx=${tx.public.txId} block=${tx.public.blockHeight} cap=${inputCap}`);
    saveResults();
  }

  // --- Commits (the last one closes the job) ---------------------------------
  results.commits = [];
  for (const c of manifest.commits) {
    const digest = unhex(c.ciphertextBytesSha256);
    const { out: tx, ms } = await timed(`commit[${c.index}]`, () =>
      deployed.callTx.commit(jobId, digest, ringDegree, paramsId));
    results.steps[`commit${c.index}Ms`] = ms;
    results.commits.push({
      index: c.index,
      value: c.value,
      ciphertextBytesSha256: c.ciphertextBytesSha256,
      txId: tx.public.txId,
      blockHeight: String(tx.public.blockHeight),
    });
    log(`commit[${c.index}] posted: tx=${tx.public.txId} block=${tx.public.blockHeight}`);
    saveResults();
  }

  // --- Settle (assigned worker) -------------------------------------------------
  const { out: settleTx, ms: settleMs } = await timed('settle', () =>
    deployed.callTx.settle(jobId, unhex(manifest.output.ciphertextBytesSha256), unhex(manifest.attestationSha256)));
  results.steps.settleMs = settleMs;
  results.settleTxId = settleTx.public.txId;
  results.settleBlockHeight = String(settleTx.public.blockHeight);
  results.outputCiphertextBytesSha256 = manifest.output.ciphertextBytesSha256;
  results.attestationSha256 = manifest.attestationSha256;
  results.attestation = manifest.attestation;
  log(`settled: tx=${results.settleTxId} block=${results.settleBlockHeight}`);
  saveResults();

  // --- Indexer verification ---------------------------------------------------
  const { ms: verifyMs } = await timed('indexer verification', async () => {
    const deadline = Date.now() + 300_000;
    for (;;) {
      const read = await providers.publicDataProvider.queryContractState(results.contractAddress);
      if (read) {
        if (read.contractState.era !== 'v9') throw new Error(`expected ledger 9 state, got ${read.contractState.era}`);
        const data = read.contractState.deserialize({ v9: ContractState }).data;
        const state = ledger(data);
        const settled = state.settled.member(jobId);
        if (settled) {
          if (String(state.inputCounts.lookup(jobId)) !== '5') throw new Error(`inputCounts ${state.inputCounts.lookup(jobId)} != 5`);
          if (state.maxInputs.lookup(jobId) !== inputCap) throw new Error('maxInputs mismatch');
          if (state.jobStates.lookup(jobId) !== JobState.SETTLED) throw new Error('job state is not SETTLED');
          if (hex(state.jobWorkers.lookup(jobId)) !== results.workerKey) throw new Error('assigned worker key mismatch');
          results.inputSetDigest = hex(state.inputSetDigests.lookup(jobId));
          if (state.jobParams.lookup(jobId) !== paramsId) throw new Error('jobParams mismatch');
          if (state.jobRingDegrees.lookup(jobId) !== ringDegree) throw new Error('jobRingDegrees mismatch');
          for (const c of manifest.commits) {
            if (!state.commitments.member(unhex(c.ciphertextBytesSha256))) {
              throw new Error(`commitment ${c.index} missing from on-chain commitments set`);
            }
          }
          if (hex(state.outputs.lookup(jobId)) !== manifest.output.ciphertextBytesSha256) throw new Error('outputs digest mismatch');
          if (hex(state.attestationDigests.lookup(jobId)) !== manifest.attestationSha256) throw new Error('attestation digest mismatch');
          results.verifiedAtBlockHeight = String(read.blockHeight ?? '');
          return;
        }
      }
      if (Date.now() > deadline) throw new Error('settled state not visible via indexer within 300 s');
      await new Promise((r) => setTimeout(r, 10_000));
    }
  });
  results.steps.verifyMs = verifyMs;
  results.verified = true;
  results.status = 'VERIFIED';
  results.finishedAt = new Date().toISOString();
  saveResults();
  log(`VERIFIED on Preview: job settled by its assigned worker, inputCounts=5, output + attestation digests match the bridge run; results at ${resultsPath}`);
  await provider.stop();
}

main().catch((e) => {
  console.error(`RUN_FAILED: ${e?.message ?? e}`);
  if (e?.stack) console.error(e.stack);
  try {
    results.status = 'FAILED';
    results.error = String(e?.message ?? e);
    saveResults();
  } catch { /* results file may not be writable in address-only mode */ }
  process.exit(1);
});
