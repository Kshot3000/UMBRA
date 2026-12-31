// Plays jobs through Cardano transactions, in Lucid's emulator: no network.
//
//     (cd .. && aiken build)
//     cargo run --release -p umbra-court --bin court-script > script.json
//     node run.mjs script.json [results.json]
//
// The disputes come from the Rust reference (crates/umbra-court). This makes
// the transactions, checks who ends up with the money, and before each kind of
// step tries it wrong: the script itself must be what refuses it.
import { readFileSync, writeFileSync } from 'node:fs';
import {
  Constr, Data, Emulator, Lucid, credentialToAddress, generateEmulatorAccountFromPrivateKey, getAddressDetails, validatorToAddress,
  validatorToScriptHash,
} from '@lucid-evolution/lucid';
import { createHash } from 'node:crypto';

const [scriptFile, resultsFile] = process.argv.slice(2);
if (!scriptFile) throw new Error('usage: run.mjs <script.json> [results.json]');
const game = JSON.parse(readFileSync(scriptFile, 'utf8'));
const blueprint = JSON.parse(readFileSync(new URL('../plutus.json', import.meta.url), 'utf8'));

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const ADA = 1_000_000n;
const FEE = 20n * ADA;
const BOND = 500n * ADA;
const STAKE = 100n * ADA;
const WINDOW = 60 * MINUTE;
const RESPONSE = 20 * MINUTE;
const LEFT = 5n * ADA; // stays with the job's record

const fund = { lovelace: 20_000n * ADA };
const [owner, worker, challenger, publisher] = [fund, fund, fund, fund].map(generateEmulatorAccountFromPrivateKey);
const emulator = new Emulator([owner, worker, challenger, publisher]);
emulator.time = Math.floor(emulator.time / SECOND) * SECOND;
const lucid = await Lucid(emulator, 'Custom');
const limits = lucid.config().protocolParameters;
const keyHash = (who) => getAddressDetails(who.address).paymentCredential.hash;

const script = { type: 'PlutusV3', script: blueprint.validators[0].compiledCode };
const policy = validatorToScriptHash(script);
const address = validatorToAddress('Custom', script);

// --- What the contract reads (lib/umbra_court/contract.ak). ---
const at = (t) => BigInt(t);
const job = new Constr(0, [
  keyHash(owner), game.circuit, game.inputs, game.bsk, game.ksk, FEE, BOND, STAKE, at(WINDOW), at(RESPONSE),
]);
const posted = new Constr(0, []);
const claimed = (claim, until) => new Constr(1, [keyHash(worker), claim, at(until)]);
const disputed = (claim, turn, until) => new Constr(2, [keyHash(worker), claim, keyHash(challenger), turn, at(until)]);
const final = (claim) => new Constr(3, [claim]);
const act = {
  claim: (claim) => new Constr(0, [keyHash(worker), claim]),
  dispute: new Constr(1, [keyHash(challenger)]),
  play: (move) => new Constr(2, [Data.from(move)]),
  refute: (refutation) => new Constr(3, [Data.from(refutation)]),
  timeout: new Constr(4, []),
  finalise: new Constr(5, []),
  cancel: new Constr(6, []),
};
const SHOW_GATES = new Constr(0, []);

// --- Transactions. ---
const records = [];
const measure = (what, signed) => {
  const tx = signed.toTransaction();
  const redeemers = tx.witness_set().redeemers()?.to_flat_format();
  let [mem, steps] = [0, 0];
  for (let i = 0; i < (redeemers?.len() ?? 0); i++) {
    mem += Number(redeemers.get(i).ex_units().mem());
    steps += Number(redeemers.get(i).ex_units().steps());
  }
  const m = { what, bytes: signed.toCBOR().length / 2, mem, steps, fee: Number(tx.body().fee()) };
  if (m.bytes > limits.maxTxSize || mem > limits.maxTxExMem || steps > limits.maxTxExSteps)
    throw new Error(`${what} is over a limit: ${JSON.stringify(m)}`);
  return m;
};
const as = (who) => lucid.selectWallet.fromPrivateKey(who.privateKey);
const land = async (what, tx) => {
  const signed = await (await tx.complete()).sign.withWallet().complete();
  const m = measure(what, signed);
  const txHash = await signed.submit();
  emulator.awaitBlock(1);
  return { ...m, txHash };
};
let refusals = 0;
const refused = async (what, tx) => {
  const error = await tx.complete().then(() => null, (e) => e);
  if (!error) throw new Error(`the contract allowed ${what}`);
  if (!/failed script execution/i.test(String(error))) throw new Error(`${what}: ${error}`);
  refusals++;
};
const interval = () => [emulator.now(), emulator.now() + 5 * MINUTE];

as(publisher);
const nobody = credentialToAddress('Custom', { type: 'Script', hash: 'ee'.repeat(28) });
const published = await land('publish the contract, once',
  lucid.newTx().pay.ToAddressWithData(nobody, undefined, {}, script));
const [reference] = await emulator.getUtxosByOutRef([{ txHash: published.txHash, outputIndex: 0 }]);

/** A job on the chain: its output and what the next one should hold. */
class Case {
  constructor() {
    this.steps = [];
  }

  get record() {
    return Data.from(this.utxo.datum);
  }

  get locked() {
    return this.utxo.assets.lovelace;
  }

  /** Spends the job. What is left out is what an honest user would do. */
  build(who, action, { state, locked, pays = [], gives = 0n, signer = who, range = interval(), tag = this.utxo }) {
    as(who); // a transaction is its wallet's from the start
    const tx = lucid.newTx()
      .readFrom([reference])
      .collectFrom([this.utxo], Data.to(action))
      .validFrom(range[0]).validTo(range[1]);
    if (state) {
      const datum = Data.to(new Constr(0, [job, state]));
      tx.pay.ToContract(address, { kind: 'inline', value: datum }, { lovelace: locked, [this.unit]: 1n });
    }
    const tagged = Data.to(new Constr(0, [tag.txHash, BigInt(tag.outputIndex)]));
    for (const [to, lovelace] of pays) tx.pay.ToAddressWithData(to.address, { kind: 'inline', value: tagged }, { lovelace });
    if (gives) tx.donateToTreasury(gives, emulator.treasury);
    if (signer) tx.addSignerKey(keyHash(signer));
    return tx;
  }

  async step(what, who, action, options) {
    const m = await land(what, this.build(who, action, options));
    this.steps.push(m);
    records.push(m);
    const [next] = (await emulator.getUtxos(address)).filter((u) => u.txHash === m.txHash);
    this.utxo = next;
  }

  async post() {
    as(owner);
    const [seed] = await lucid.wallet().getUtxos();
    const ref = new Constr(0, [seed.txHash, BigInt(seed.outputIndex)]);
    // As the ledger's `serialise_data` writes it.
    this.unit = policy + createHash('sha256').update(Buffer.from(Data.to(ref), 'hex')).digest('hex');
    const datum = Data.to(new Constr(0, [job, posted]));
    const tx = (lovelace, minted = 1n) => lucid.newTx()
      .collectFrom([seed])
      .readFrom([reference])
      .mintAssets({ [this.unit]: minted }, Data.to(new Constr(0, [ref])))
      .pay.ToContract(address, { kind: 'inline', value: datum }, { lovelace, [this.unit]: minted });
    await refused('a job without its fee', tx(LEFT));
    await refused('two tokens for one job', tx(FEE + LEFT, 2n));
    const m = await land('post a job', tx(FEE + LEFT));
    this.steps.push(m);
    records.push(m);
    [this.utxo] = (await emulator.getUtxos(address)).filter((u) => u.txHash === m.txHash);
  }

  async claim(claim) {
    const range = interval();
    const next = { state: claimed(claim, range[1] + WINDOW), locked: this.locked + BOND, range };
    await refused('a claim without its bond', this.build(worker, act.claim(claim), { ...next, locked: this.locked }));
    await refused('a claim in another name', this.build(challenger, act.claim(claim), next));
    await this.step('claim it, with a bond', worker, act.claim(claim), next);
    this.claimedAs = claim;
    this.until = range[1] + WINDOW;
  }

  async dispute() {
    const range = interval();
    const next = { state: disputed(this.claimedAs, SHOW_GATES, range[1] + RESPONSE), locked: this.locked + STAKE, range };
    await refused('a dispute without a stake', this.build(challenger, act.dispute, { ...next, locked: this.locked }));
    await this.step('dispute the claim', challenger, act.dispute, next);
    this.until = range[1] + RESPONSE;
  }

  async play({ worker: isWorkers, move, turn }) {
    const [who, other] = isWorkers ? [worker, challenger] : [challenger, worker];
    const range = interval();
    const next = { state: disputed(this.claimedAs, Data.from(turn), range[1] + RESPONSE), locked: this.locked, range };
    await refused('a move by the other side', this.build(other, act.play(move), next));
    await refused('a move that leaves the turn as it was',
      this.build(who, act.play(move), { ...next, state: this.record.fields[1] }));
    await this.step(isWorkers ? 'worker shows' : 'challenger points', who, act.play(move), next);
    this.until = range[1] + RESPONSE;
  }

  /** The worker lost. `why` is the action that shows it. */
  async strike(what, why) {
    const good = {
      state: posted,
      locked: this.locked - BOND - STAKE,
      pays: [[challenger, STAKE + BOND / 2n]],
      gives: BOND / 2n,
    };
    const wrong = async (how, change) => refused(how, this.build(challenger, why, { ...good, ...change }));
    await wrong('a strike that skips the treasury', { gives: 0n });
    await wrong('a strike that gives the treasury less', { gives: BOND / 2n - 1n });
    await wrong('a strike that pays somebody else', { pays: [[publisher, STAKE + BOND / 2n]] });
    await wrong('a strike that keeps some of the fee', { locked: good.locked - 1n });
    await wrong('a payout tagged for another job', { tag: reference });
    const before = emulator.treasury;
    await this.step(what, challenger, why, good);
    if (emulator.treasury - before !== BOND / 2n) throw new Error('the treasury did not get its half');
    if (this.locked !== FEE + LEFT) throw new Error('the job is not whole again');
  }

  async finalise() {
    const end = { state: final(this.claimedAs), locked: LEFT, pays: [[worker, BOND + FEE]] };
    await refused('an early end', this.build(worker, act.finalise, end));
    emulator.awaitSlot((this.until - emulator.now()) / SECOND + 1);
    await refused('an end that pays somebody else', this.build(worker, act.finalise, { ...end, pays: [[challenger, BOND + FEE]] }));
    await this.step('the window closes, the worker is paid', worker, act.finalise, end);
  }
}

const cases = [];
const run = async (what, play) => {
  const c = new Case();
  await c.post();
  await play(c);
  cases.push({ what, steps: c.steps.map(({ txHash, ...m }) => m) });
  const biggest = (k) => Math.max(...c.steps.map((s) => s[k]));
  const fees = c.steps.reduce((n, s) => n + s.fee, 0) / 1e6;
  console.log(`${what}\n  ${c.steps.length} transactions, at most ${biggest('bytes')} B, ` +
    `${(100 * biggest('mem') / Number(limits.maxTxExMem)).toFixed(1)}% mem, ` +
    `${(100 * biggest('steps') / Number(limits.maxTxExSteps)).toFixed(1)}% steps; fees ${fees.toFixed(2)} ada in all`);
};

await run('an honest worker, nobody objects', async (c) => {
  await c.claim(game.claim);
  await c.finalise();
});
for (const d of game.disputes) {
  await run(`a worker lies about ${d.what}`, async (c) => {
    await c.claim(d.claim);
    await c.dispute();
    for (const move of d.moves) await c.play(move);
    // The proof of another lie proves nothing here.
    const other = game.disputes.find((o) => o !== d).refutation;
    await refused('a proof of something else', c.build(challenger, act.refute(other), {
      state: posted, locked: c.locked - BOND - STAKE, pays: [[challenger, STAKE + BOND / 2n]], gives: BOND / 2n,
    }));
    await c.strike('challenger proves the lie', act.refute(d.refutation));
  });
}
await run('a worker that stops answering', async (c) => {
  await c.claim(game.disputes[0].claim);
  await c.dispute();
  await refused('a timeout before its time', c.build(challenger, act.timeout, {
    state: posted, locked: c.locked - BOND - STAKE, pays: [[challenger, STAKE + BOND / 2n]], gives: BOND / 2n,
  }));
  emulator.awaitSlot((c.until - emulator.now()) / SECOND + 1);
  await c.strike('the worker is out of time', act.timeout);
});
await run('a challenger that has nothing to show', async (c) => {
  // The game against an honest worker is the first move of any: the worker
  // shows its gates, and there is no wrong one to point at.
  await c.claim(game.disputes[0].claim);
  await c.dispute();
  await c.play(game.disputes[0].moves[0]);
  emulator.awaitSlot((c.until - emulator.now()) / SECOND + 1);
  const range = interval();
  const next = { state: claimed(c.claimedAs, range[1] + WINDOW), locked: c.locked - STAKE, pays: [[worker, STAKE]], range };
  await c.step('the challenger is out of time', worker, act.timeout, next);
  c.until = range[1] + WINDOW;
  await c.finalise();
});

const network = { maxTxSize: limits.maxTxSize, maxTxExMem: Number(limits.maxTxExMem), maxTxExSteps: Number(limits.maxTxExSteps) };
console.log(`${refusals} wrong transactions refused by the contract`);
console.log(`publishing the contract: ${published.bytes} B, once`);
if (resultsFile) {
  const { txHash, ...publish } = published;
  writeFileSync(resultsFile, JSON.stringify({
    note: 'Lucid Evolution emulator, not a network. Written by contracts/cardano/emulator/run.mjs.',
    gates: game.gates, limits: network, refusals, publish, cases,
  }, null, 1) + '\n');
}
