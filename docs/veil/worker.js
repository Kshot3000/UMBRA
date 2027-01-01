'use strict';
// Runs the prover and both helpers off the page's own thread. The module asks
// the system for randomness, the time and a way to print errors. This is all
// of that it gets: no files and no network.
let game;
const view = () => new DataView(game.memory.buffer);
const bytes = (at, len) => new Uint8Array(game.memory.buffer, at, len);
let said = '';

const system = {
  random_get(at, len) {
    for (let i = 0; i < len; i += 65536) crypto.getRandomValues(bytes(at + i, Math.min(65536, len - i)));
    return 0;
  },
  clock_time_get(_id, _precision, at) {
    view().setBigUint64(at, BigInt(Math.round(performance.now() * 1e6)), true);
    return 0;
  },
  environ_sizes_get(count, size) {
    view().setUint32(count, 0, true);
    view().setUint32(size, 0, true);
    return 0;
  },
  environ_get: () => 0,
  sched_yield: () => 0,
  fd_write(_fd, list, count, written) {
    let total = 0;
    for (let i = 0; i < count; i += 1) {
      const at = view().getUint32(list + 8 * i, true);
      const len = view().getUint32(list + 8 * i + 4, true);
      said += new TextDecoder().decode(bytes(at, len).slice());
      total += len;
    }
    view().setUint32(written, total, true);
    return 0;
  },
  proc_exit(code) { throw new Error(`the prover stopped (${code})`); },
};

const json = () => JSON.parse(new TextDecoder().decode(bytes(game.text_at(), game.text_len())));

const steps = {
  async setup({file}) {
    const response = await fetch(file);
    if (!response.ok) throw new Error(`${file}: ${response.status}`);
    const {instance} = await WebAssembly.instantiate(await response.arrayBuffer(), {wasi_snapshot_preview1: system});
    game = instance.exports;
    game._initialize();
    game.setup();
    return json();
  },
  play({secret, mode}) {
    const text = new TextEncoder().encode(secret);
    const at = game.input_at(text.length);
    bytes(at, text.length).set(text);
    game.play(mode);
    const len = game.numbers_len();
    return {...json(), sent: len, numbers: bytes(game.numbers_at(), Math.min(len, 40960)).slice()};
  },
};

let line = Promise.resolve();
self.onmessage = ({data: {id, step, ...input}}) => {
  line = line.then(async () => {
    said = '';
    try {
      self.postMessage({id, result: await steps[step](input)});
    } catch (error) {
      self.postMessage({id, error: said.trim() || String(error.message || error)});
    }
  });
};
