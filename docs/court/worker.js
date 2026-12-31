'use strict';
// Runs the auction off the page's own thread. The keys and the bids stay in
// this worker's memory.
let game;
let facts;

const text = () => new TextDecoder().decode(new Uint8Array(game.memory.buffer, game.text_at(), game.text_len()));
const json = () => JSON.parse(text());

async function load() {
  if (game) return;
  const response = await fetch('umbra_court.wasm');
  if (!response.ok) throw new Error(`umbra_court.wasm: ${response.status}`);
  const {instance} = await WebAssembly.instantiate(await response.arrayBuffer(), {});
  game = instance.exports;
}

const steps = {
  async setup({bidders, bits, reserve}) {
    await load();
    crypto.getRandomValues(new Uint8Array(game.memory.buffer, game.seed_at(), 32));
    game.setup(bidders, bits, reserve);
    facts = json();
    return facts;
  },
  seal({bids}) {
    game.again();
    return bids.map((amount) => {
      game.bid(amount);
      return text();
    });
  },
  compute(_, progress) {
    for (let done = 0; done < facts.gates;) {
      done = game.compute();
      progress(done);
    }
    game.answer(0);
    return json();
  },
  claim({lie}, progress) {
    if (!lie) game.behave();
    else if (lie.rig) game.rig(lie.winner, lie.price);
    else game.tamper(lie.gate, lie.step, lie.page, lie.word, lie.by);
    for (let done = 0; done < facts.gates;) {
      done = game.cheat();
      progress(done);
    }
    game.answer(1);
    const answer = json();
    game.trial();
    return {answer, ...json()};
  },
};

let line = Promise.resolve();
self.onmessage = ({data: {id, step, ...input}}) => {
  line = line.then(async () => {
    try {
      const result = await steps[step](input, (done) => self.postMessage({id, done}));
      self.postMessage({id, result});
    } catch (error) {
      self.postMessage({id, error: String(error.message || error)});
    }
  });
};
