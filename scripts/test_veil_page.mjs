// Runs the page's own worker.js and WebAssembly in Node: an honest proof, each
// helper lying, and one that leaves.
//
//     node scripts/test_veil_page.mjs [docs/veil/umbra_veil.wasm]
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';

const file = process.argv[2] ?? 'docs/veil/umbra_veil.wasm';
const replies = new Map();
const self = {postMessage: ({id, result, error}) => replies.get(id)(error ? Promise.reject(new Error(error)) : result)};
const fetch = async () => new Response(readFileSync(file));
const context = {self, fetch, crypto, performance, WebAssembly, TextEncoder, TextDecoder};
vm.runInNewContext(readFileSync(new URL('../docs/veil/worker.js', import.meta.url), 'utf8'), context);
let calls = 0;
const ask = (step, input) => new Promise((done) => {
  replies.set(calls += 1, done);
  self.onmessage({data: {id: calls, step, ...input}});
});

const {rows, handed_out: steps} = await ask('setup', {file});
assert(steps >= 5);
const secret = 'meet me at the east gate';
const honest = await ask('play', {secret, mode: 0});
assert.equal(honest.accepted, true);
assert.equal(honest.seeds.length, steps);
assert.equal(honest.sent, steps * rows * 32);
assert(!Buffer.from(honest.numbers).includes('east'));
for (const liar of [1, 2]) {
  const round = await ask('play', {secret, mode: liar});
  assert.deepEqual([round.accepted, round.proof, [...round.caught]], [false, '', [liar]]);
}
const left = await ask('play', {secret: '', mode: 3});
assert.equal(left.accepted, true);
assert(left.fallbacks > 0);

// The page's numbers are the recorded ones.
const results = JSON.parse(readFileSync(new URL('../docs/veil/results.json', import.meta.url)));
const log = readFileSync(new URL(`../docs/${results.page.source}`, import.meta.url), 'utf8');
const [, part] = log.split('# --- ');  // WebAssembly at 50 Mbit/s
const runs = part.split('\n').filter((l) => l.startsWith('{')).map((l) => JSON.parse(l)).filter((r) => r.k === 13);
const median = (v) => v.sort((a, b) => a - b)[Math.floor(v.length / 2)];
const middle = (helped, what) => median(runs.filter((r) => r.helped === helped).map((r) => r[what]));
assert.equal(results.page.alone_s, middle(false, 'total_s'));
assert.equal(results.page.own_work_s, middle(true, 'own_work_s'));
const {upload_bytes: sent, round_trips_s: trips, helper_s: helpers} = results.page;
assert(Math.abs(sent * 8 / 50e6 + trips + helpers - middle(true, 'waiting_s')) < 0.001);
assert.equal(sent, runs.find((r) => r.helped).upload_bytes);
console.log(`PASS: ${file} proves, catches both liars, survives one leaving, and shows the recorded timings.`);
