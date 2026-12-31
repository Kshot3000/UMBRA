// Runs the page's WebAssembly in Node: an honest operator, a rigged result and
// one wrong number. The honest root must be the one the native build gets from
// the same seed (crates/umbra-court-web/src/lib.rs).
//
//     node scripts/test_court_page.mjs docs/court/umbra_court.wasm
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';

const file = process.argv[2] ?? 'docs/court/umbra_court.wasm';
const {instance: {exports: game}} = await WebAssembly.instantiate(readFileSync(file), {});
const json = () => JSON.parse(new TextDecoder().decode(new Uint8Array(game.memory.buffer, game.text_at(), game.text_len())));
const claim = () => {
  while (game.cheat() < facts.gates);
  game.answer(1);
  const answer = json();
  game.trial();
  return {answer, ...json()};
};

new Uint8Array(game.memory.buffer, game.seed_at(), 32).fill(9);
game.setup(3, 3, 1);
const facts = json();
for (const amount of [4, 7, 2]) game.bid(amount);
while (game.compute() < facts.gates);

const [, root] = readFileSync(new URL('../crates/umbra-court-web/src/lib.rs', import.meta.url), 'utf8').match(/ROOT: &str = "(\w+)"/);
game.behave();
const honest = claim();
assert.deepEqual(honest.answer, {winner: 2, price: 7});
assert.equal(honest.end, null);
assert.equal(honest.claimed, root, 'the browser and the native build disagree');

game.rig(3, 2);
const rigged = claim();
assert.deepEqual(rigged.answer, {winner: 3, price: 2});
assert.equal(rigged.end.kind, 'accumulator');

for (const [page, kind] of [[2, 'half'], [9, 'product'], [13, 'half_back'], [18, 'accumulator']]) {
  game.tamper(1, 300, page, 77, 1);
  const {end, moves} = claim();
  assert.equal(moves.length, 7);
  assert.deepEqual([end.gate, end.step, end.kind, end.word], [1, 300, kind, 77]);
  assert.equal((end.wrote - end.right + 998244353) % 998244353, 1);
}
console.log(`PASS: ${file} agrees with the native build, and five lies out of five are caught.`);
