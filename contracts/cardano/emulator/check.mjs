// Compares two results of run.mjs. Keys are new in each run, which moves an
// encoding by a few bytes, and the order of inputs, so near is good enough.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const [recorded, now] = process.argv.slice(2).map((f) => JSON.parse(readFileSync(f, 'utf8')));
const near = (a, b, what) => assert(Math.abs(a - b) <= 0.1 * a, `${what}: ${a} recorded, ${b} now`);
assert.deepEqual(now.limits, recorded.limits);
assert.equal(now.refusals, recorded.refusals);
assert.deepEqual(now.cases.map((c) => [c.what, c.steps.length]), recorded.cases.map((c) => [c.what, c.steps.length]));
now.cases.forEach((c, i) => c.steps.forEach((s, j) => {
  for (const k of ['bytes', 'mem', 'steps', 'fee']) near(recorded.cases[i].steps[j][k], s[k], `${c.what}, ${s.what}, ${k}`);
}));
console.log('the recorded costs still hold');
