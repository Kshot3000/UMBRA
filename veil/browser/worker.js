// Runs examples/browser_prover.rs in a worker, with helpers on other machines.
import {Helpers, missing} from './link.js';

let prover;
const memory = () => prover.memory;
const view = () => new DataView(memory().buffer);
const bytes = (at, len) => new Uint8Array(memory().buffer, at, len);
let said = '';

// What the module may ask of the system: randomness, the time, and a way to
// print errors.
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
      const len = view().getUint32(list + 8 * i + 4, true);
      said += new TextDecoder().decode(bytes(view().getUint32(list + 8 * i, true), len).slice());
      total += len;
    }
    view().setUint32(written, total, true);
    return 0;
  },
  proc_exit(code) { throw new Error(`the prover stopped (${code})`); },
};

let helpers;
let points;

const steps = {
  /** `circuit` is 0 or 1, as in browser_prover.rs. */
  async setup({circuit}) {
    if (missing()) throw new Error(`this browser has no ${missing()}`);
    helpers = new Helpers(memory);
    const get = async (file) => (await fetch(file)).arrayBuffer();
    const [code, srs] = await Promise.all([get('prover.wasm'), get('points.srs')]);
    const {instance} = await WebAssembly.instantiate(code, {wasi_snapshot_preview1: system, veil: helpers.imports});
    prover = instance.exports;
    prover._initialize?.();
    const at = prover.input_at(srs.byteLength);
    bytes(at, srs.byteLength).set(new Uint8Array(srs));
    const id = prover.setup(circuit);
    points = bytes(id, 32).slice();
    return {};
  },

  /** For tests: `lie` names a helper (0 or 1) whose third answer is replaced,
   *  and `pause` is how many ms this thread is busy before the third request. */
  async prove({to, lie, pause}) {
    if (to) await helpers.connect(to, points);
    if (lie !== undefined) {
      const link = helpers.links[lie];
      const receive = link.receive.bind(link);
      let count = 0;
      let last;
      link.receive = async (len) => {
        const reply = await receive(len);
        count += 1;
        if (count === 3) return last;
        last = reply;
        return reply;
      };
    }
    if (pause) {
      const link = helpers.links[0];
      const send = link.send.bind(link);
      let count = 0;
      link.send = (request) => {
        count += 1;
        if (count === 3) for (const end = performance.now() + pause; performance.now() < end;);
        send(request);
      };
    }
    await WebAssembly.promising(prover.prove)(to ? 1 : 0);
    helpers.close();
    return JSON.parse(new TextDecoder().decode(bytes(prover.text_at(), prover.text_len()).slice()));
  },
};

self.onmessage = async ({data: {id, step, ...input}}) => {
  try {
    self.postMessage({id, result: await steps[step](input)});
  } catch (error) {
    self.postMessage({id, error: said || String(error.message || error)});
  }
};
