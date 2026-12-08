// Simulator tests for contracts/umbra-tally.compact (v2).
//
// Runs the compiled contract's circuits locally with
// @midnight-ntwrk/compact-runtime — no chain, wallet or proof server.
// Requires the compiled output at contracts/managed/umbra-tally, e.g.
//   compact compile +0.36.1 --skip-zk umbra-tally.compact managed/umbra-tally
// CI does exactly that in the "Compact contract" job.
//
// Run (from contracts/): npm test

import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'node:test';
import {
  createCircuitContext,
  createConstructorContext,
  sampleContractAddress,
} from '@midnight-ntwrk/compact-runtime';
import { Contract, JobState, ledger, pureCircuits } from '../managed/umbra-tally/contract/index.js';

const sha256 = (text) => new Uint8Array(createHash('sha256').update(text).digest());
const hex = (bytes) => Buffer.from(bytes).toString('hex');

const COIN_PK = '0'.repeat(64);
const PARAMS_ID = 0x5a192a64c91b4e07n; // v1, N=1024 — the U6 live run's set
const RING = 1024n;

const witnesses = {
  localSecretKey: ({ privateState }) => [privateState, privateState.secretKey],
};

// One deployed contract plus "who is calling": each call runs as the
// party whose secret is currently in private state.
class TallySim {
  static async create() {
    const sim = new TallySim();
    sim.contract = new Contract(witnesses);
    sim.address = sampleContractAddress();
    // Generated constructors may be sync or async depending on the
    // compiler; await covers both.
    const init = await sim.contract.initialState(
      createConstructorContext({ secretKey: sha256('party:registrar') }, COIN_PK),
    );
    assert.ok(init?.currentContractState, `unexpected initialState result: ${Object.keys(init ?? {})}`);
    sim.state = init.currentContractState;
    return sim;
  }

  as(name) {
    this.secret = sha256(`party:${name}`);
    return this;
  }

  async call(circuit, ...args) {
    const context = createCircuitContext({
      circuitId: circuit,
      contractAddress: this.address,
      coinPublicKeyOrZswapState: COIN_PK,
      contractState: this.state,
      privateState: { secretKey: this.secret },
    });
    const out = await this.contract.impureCircuits[circuit](context, ...args);
    this.state = out.context.callContext.currentQueryContext.state;
    return out.result;
  }

  ledger() {
    return ledger(this.state);
  }

  // Merkle path of a registered contributor's leaf, read from the
  // public ledger the way a DApp would.
  pathFor(name) {
    const leaf = pureCircuits.contributorLeaf(sha256(`party:${name}`));
    const found = this.ledger().contributors.findPathForLeaf(leaf);
    assert.ok(found, `no path for ${name}`);
    return found.path;
  }

  static leafOf(name) {
    return pureCircuits.contributorLeaf(sha256(`party:${name}`));
  }

  static workerKeyOf(name) {
    return pureCircuits.workerKey(sha256(`party:${name}`));
  }
}

const job = sha256('umbra-live-preview-tally-1');
const digest = (i) => sha256(`ciphertext-${i}`);

async function openFiveInputJob(sim) {
  await sim.as('requester').call('openJob', job, RING, PARAMS_ID, 5n, TallySim.workerKeyOf('worker'), false);
}

test('full lifecycle: open -> 5 commits close the job -> assigned worker settles', async () => {
  const sim = await TallySim.create();
  await openFiveInputJob(sim);
  assert.equal(sim.ledger().jobStates.lookup(job), JobState.OPEN);
  const startDigest = hex(sim.ledger().inputSetDigests.lookup(job));

  for (let i = 0; i < 5; i++) await sim.as(`bidder-${i}`).call('commit', job, digest(i), RING, PARAMS_ID);
  const l = sim.ledger();
  assert.equal(l.inputCounts.lookup(job), 5n);
  assert.equal(l.jobStates.lookup(job), JobState.CLOSED, 'reaching the cap closes the job');
  assert.notEqual(hex(l.inputSetDigests.lookup(job)), startDigest, 'commits fold into the input-set digest');
  for (let i = 0; i < 5; i++) assert.ok(l.commitments.member(digest(i)));

  await sim.as('worker').call('settle', job, sha256('output'), sha256('attestation'));
  const done = sim.ledger();
  assert.equal(done.jobStates.lookup(job), JobState.SETTLED);
  assert.ok(done.settled.member(job));
  assert.equal(hex(done.outputs.lookup(job)), hex(sha256('output')));
  assert.equal(hex(done.attestationDigests.lookup(job)), hex(sha256('attestation')));
});

test('only the assigned worker can settle', async () => {
  const sim = await TallySim.create();
  await openFiveInputJob(sim);
  for (let i = 0; i < 5; i++) await sim.as(`bidder-${i}`).call('commit', job, digest(i), RING, PARAMS_ID);
  await assert.rejects(() => sim.as('mallory').call('settle', job, sha256('forged'), sha256('forged')), /assigned worker/);
  await assert.rejects(() => sim.as('requester').call('settle', job, sha256('forged'), sha256('forged')), /assigned worker/);
  assert.equal(sim.ledger().jobStates.lookup(job), JobState.CLOSED);
});

test('an open job cannot be settled, and a settled job cannot be settled again', async () => {
  const sim = await TallySim.create();
  await openFiveInputJob(sim);
  await sim.as('bidder-0').call('commit', job, digest(0), RING, PARAMS_ID);
  await assert.rejects(() => sim.as('worker').call('settle', job, sha256('o'), sha256('a')), /not closed/);
  await sim.as('requester').call('closeJob', job);
  await sim.as('worker').call('settle', job, sha256('o'), sha256('a'));
  await assert.rejects(() => sim.as('worker').call('settle', job, sha256('o2'), sha256('a2')), /not closed/);
});

test('commits are refused when the job is full, closed, mismatched or duplicated', async () => {
  const sim = await TallySim.create();
  await sim.as('requester').call('openJob', job, RING, PARAMS_ID, 2n, TallySim.workerKeyOf('worker'), false);
  await assert.rejects(() => sim.as('b').call('commit', job, digest(0), RING, PARAMS_ID + 1n), /Parameter set/);
  await assert.rejects(() => sim.as('b').call('commit', job, digest(0), 2048n, PARAMS_ID), /Ring degree/);
  await sim.as('b').call('commit', job, digest(0), RING, PARAMS_ID);
  await assert.rejects(() => sim.as('c').call('commit', job, digest(0), RING, PARAMS_ID), /already posted/);
  await sim.as('c').call('commit', job, digest(1), RING, PARAMS_ID);
  await assert.rejects(() => sim.as('d').call('commit', job, digest(2), RING, PARAMS_ID), /not open/);
  await assert.rejects(() => sim.as('d').call('commit', sha256('no-such-job'), digest(3), RING, PARAMS_ID), /does not exist/);
});

test('only the requester can close or cancel, and close needs an input', async () => {
  const sim = await TallySim.create();
  await openFiveInputJob(sim);
  await assert.rejects(() => sim.as('requester').call('closeJob', job), /no committed inputs/);
  await sim.as('b').call('commit', job, digest(0), RING, PARAMS_ID);
  await assert.rejects(() => sim.as('mallory').call('closeJob', job), /requester/);
  await assert.rejects(() => sim.as('mallory').call('cancelJob', job), /requester/);
  await sim.as('requester').call('cancelJob', job);
  assert.equal(sim.ledger().jobStates.lookup(job), JobState.CANCELLED);
  await assert.rejects(() => sim.as('worker').call('settle', job, sha256('o'), sha256('a')), /not closed/);
  await assert.rejects(() => sim.as('requester').call('cancelJob', job), /no longer be cancelled/);
});

test('a job id cannot be reopened and needs a non-zero cap', async () => {
  const sim = await TallySim.create();
  await assert.rejects(
    () => sim.as('requester').call('openJob', job, RING, PARAMS_ID, 0n, TallySim.workerKeyOf('worker'), false),
    /at least 1/,
  );
  await openFiveInputJob(sim);
  await assert.rejects(() => sim.as('mallory').call('openJob', job, RING, PARAMS_ID, 5n, TallySim.workerKeyOf('mallory'), false),
    /already exists/,
  );
});

test('role keys are domain-separated', async () => {
  const sk = sha256('party:same');
  assert.notEqual(hex(pureCircuits.workerKey(sk)), hex(pureCircuits.requesterKey(sk)));
});

test('restricted job: only registered contributors commit, once each, unlinkably', async () => {
  const sim = await TallySim.create();
  for (const name of ['alice', 'bob', 'carol']) {
    await sim.as('registrar').call('registerContributor', TallySim.leafOf(name));
  }
  await assert.rejects(() => sim.as('mallory').call('registerContributor', TallySim.leafOf('mallory')), /registrar/);
  await assert.rejects(() => sim.as('registrar').call('registerContributor', TallySim.leafOf('alice')), /already registered/);

  await sim.as('requester').call('openJob', job, RING, PARAMS_ID, 3n, TallySim.workerKeyOf('worker'), true);
  await assert.rejects(() => sim.as('alice').call('commit', job, digest(0), RING, PARAMS_ID), /restricted/);

  await sim.as('alice').call('commitEligible', job, digest(0), RING, PARAMS_ID, sim.pathFor('alice'));
  await assert.rejects(
    () => sim.as('alice').call('commitEligible', job, digest(9), RING, PARAMS_ID, sim.pathFor('alice')),
    /already committed/,
  );
  // An outsider cannot reuse someone else's path: the leaf is derived
  // from the caller's own secret in-circuit.
  await assert.rejects(
    () => sim.as('mallory').call('commitEligible', job, digest(1), RING, PARAMS_ID, sim.pathFor('bob')),
    /not a registered contributor/,
  );
  await sim.as('bob').call('commitEligible', job, digest(1), RING, PARAMS_ID, sim.pathFor('bob'));
  await sim.as('carol').call('commitEligible', job, digest(2), RING, PARAMS_ID, sim.pathFor('carol'));
  const l = sim.ledger();
  assert.equal(l.inputCounts.lookup(job), 3n);
  assert.equal(l.jobStates.lookup(job), JobState.CLOSED);
  // No contributor leaf appears as a nullifier: commits do not reveal who.
  for (const name of ['alice', 'bob', 'carol']) assert.ok(!l.nullifiers.member(TallySim.leafOf(name)));
});

test('nullifiers differ per job, so one contributor can join two jobs', async () => {
  const sim = await TallySim.create();
  await sim.as('registrar').call('registerContributor', TallySim.leafOf('alice'));
  const job2 = sha256('second-job');
  await sim.as('requester').call('openJob', job, RING, PARAMS_ID, 2n, TallySim.workerKeyOf('worker'), true);
  await sim.as('requester').call('openJob', job2, RING, PARAMS_ID, 2n, TallySim.workerKeyOf('worker'), true);
  await sim.as('alice').call('commitEligible', job, digest(0), RING, PARAMS_ID, sim.pathFor('alice'));
  await sim.as('alice').call('commitEligible', job2, digest(1), RING, PARAMS_ID, sim.pathFor('alice'));
  const sk = sha256('party:alice');
  assert.notEqual(hex(pureCircuits.jobNullifier(sk, job)), hex(pureCircuits.jobNullifier(sk, job2)));
});

test('an unrestricted job refuses commitEligible', async () => {
  const sim = await TallySim.create();
  await sim.as('registrar').call('registerContributor', TallySim.leafOf('alice'));
  await openFiveInputJob(sim);
  await assert.rejects(
    () => sim.as('alice').call('commitEligible', job, digest(0), RING, PARAMS_ID, sim.pathFor('alice')),
    /not restricted/,
  );
});
