// Runs a WebAssembly program with arguments, a clock, randomness and this
// process's input and output, and nothing else. Node's own WASI layer crashed
// in long proving runs.
//
//     node scripts/run_wasi.mjs <program.wasm> [arguments...]
import fs from 'node:fs';

const [file, ...rest] = process.argv.slice(2);
const args = ['program', ...rest].map((a) => new TextEncoder().encode(`${a}\0`));
let program;
const view = () => new DataView(program.memory.buffer);
const bytes = (at, len) => new Uint8Array(program.memory.buffer, at, len);

/** Calls `step` on each buffer of a WASI list until one is not filled. */
function each(list, count, step) {
  let total = 0;
  for (let i = 0; i < count; i += 1) {
    const at = view().getUint32(list + 8 * i, true);
    const len = view().getUint32(list + 8 * i + 4, true);
    const done = len === 0 ? 0 : step(bytes(at, len));
    total += done;
    if (done < len) break;
  }
  return total;
}

const system = {
  random_get(at, len) {
    for (let i = 0; i < len; i += 65536) crypto.getRandomValues(bytes(at + i, Math.min(65536, len - i)));
    return 0;
  },
  clock_time_get(_id, _precision, at) {
    view().setBigUint64(at, process.hrtime.bigint(), true);
    return 0;
  },
  environ_sizes_get(count, size) {
    view().setUint32(count, 0, true);
    view().setUint32(size, 0, true);
    return 0;
  },
  environ_get: () => 0,
  sched_yield: () => 0,
  args_sizes_get(count, size) {
    view().setUint32(count, args.length, true);
    view().setUint32(size, args.reduce((t, a) => t + a.length, 0), true);
    return 0;
  },
  args_get(pointers, text) {
    for (const a of args) {
      view().setUint32(pointers, text, true);
      bytes(text, a.length).set(a);
      pointers += 4;
      text += a.length;
    }
    return 0;
  },
  fd_read(fd, list, count, read) {
    view().setUint32(read, each(list, count, (b) => fs.readSync(fd, b)), true);
    return 0;
  },
  fd_write(fd, list, count, written) {
    view().setUint32(written, each(list, count, (b) => fs.writeSync(fd, b)), true);
    return 0;
  },
  proc_exit(code) { process.exit(code); },
};

const module = await WebAssembly.compile(fs.readFileSync(file));
const imports = {};
for (const {name} of WebAssembly.Module.imports(module)) {
  imports[name] = system[name] ?? (() => { throw new Error(`not offered: ${name}`); });
}
program = (await WebAssembly.instantiate(module, {wasi_snapshot_preview1: imports})).exports;
program._start();
