// A real browser proves with two helper processes over WebTransport, behind a
// link as slow as a home connection. First it checks a wrong fingerprint,
// liars, a slow device and a helper that dies; then it times proofs.
//
//     node scripts/test_veil_browser.mjs <folder with umbra-helper> <test_points> \
//         <browser_prover.wasm> <upload Mbit/s> <round trip ms> <pairs of proofs> [spend]
//
// With `spend` the circuit is Midnight's own for spending a private coin. The
// prover is then the one built in veil/wallet, and only the timing is done.
//
// Needs Playwright with Chromium, or VEIL_BROWSER=chrome for an installed Chrome. Each helper gets the graphics card with its
// own number.
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import dgram from 'node:dgram';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import http from 'node:http';
import {createRequire} from 'node:module';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {createInterface} from 'node:readline';

const {chromium} = createRequire(import.meta.url)('playwright');
const [helper, makePoints, wasm, mbit, rtt, pairs, circuit] = process.argv.slice(2);
const folder = mkdtempSync(join(tmpdir(), 'umbra-veil-'));
const points = join(folder, 'points.srs');
execFileSync(makePoints, [circuit === 'spend' ? '15' : '13', points]);

const running = [];
async function start(card) {
  const child = spawn(helper, ['127.0.0.1:0', points], {
    env: {...process.env, CUDA_VISIBLE_DEVICES: String(card)}, stdio: ['ignore', 'pipe', 'inherit'],
  });
  running.push(child);
  const lines = createInterface({input: child.stdout})[Symbol.asyncIterator]();
  const first = (await lines.next()).value;
  console.error(`helper ${card + 1}: ${first}`);
  const fingerprint = (await lines.next()).value.split(' ')[1];
  return {child, fingerprint, port: Number(first.match(/:(\d+) /)[1])};
}

// Both links share one upload limit. Downloads are only delayed: an answer is
// 49 bytes. Nothing is dropped, so a long queue forms, as in a home router.
let busy = 0;
const sockets = [];
async function slowLink(port) {
  const near = dgram.createSocket('udp4');
  const far = dgram.createSocket('udp4');
  for (const s of [near, far]) {
    sockets.push(s);
    await new Promise((done) => s.bind(0, '127.0.0.1', done));
    s.setRecvBufferSize(4 << 20);
  }
  let browser;
  const later = (ms, f) => setTimeout(f, ms);
  near.on('message', (m, from) => {
    browser = from.port;
    const now = performance.now();
    busy = Math.max(busy, now) + m.length * 8 / (mbit * 1000);
    later(busy - now + rtt / 2, () => far.send(m, port, '127.0.0.1'));
  });
  far.on('message', (m) => later(rtt / 2, () => near.send(m, browser, '127.0.0.1')));
  return near.address().port;
}

const page = new URL('../veil/browser/', import.meta.url);
const files = {
  '/': ['text/html', () => '<!doctype html><title>Veil in a browser</title>'],
  '/worker.js': ['text/javascript', () => readFileSync(new URL('worker.js', page))],
  '/link.js': ['text/javascript', () => readFileSync(new URL('link.js', page))],
  '/prover.wasm': ['application/wasm', () => readFileSync(wasm)],
  '/points.srs': ['application/octet-stream', () => readFileSync(points)],
};
const server = http.createServer((q, r) => {
  const [type, body] = files[q.url] ?? ['text/plain', () => ''];
  r.writeHead(files[q.url] ? 200 : 404, {'content-type': type});
  r.end(body());
});

let browser;
try {
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  const helpers = [await start(0), await start(1)];
  browser = await chromium.launch({channel: process.env.VEIL_BROWSER});
  const tab = await browser.newPage();
  await tab.goto(`http://127.0.0.1:${server.address().port}/`);
  await tab.evaluate(() => {
    const worker = new Worker('worker.js', {type: 'module'});
    const waiting = new Map();
    let calls = 0;
    worker.onmessage = ({data: {id, result, error}}) => waiting.get(id)(result ?? {error});
    window.ask = (step, input) => new Promise((done) => {
      waiting.set(calls += 1, done);
      worker.postMessage({id: calls, step, ...input});
    });
  });
  const ask = (step, input = {}) => tab.evaluate(([s, i]) => window.ask(s, i), [step, input]);
  console.error(`Chromium ${browser.version()}`);
  assert.deepEqual(await ask('setup', {circuit: circuit === 'spend' ? 1 : 0}), {});

  const direct = helpers.map((h) => ({address: `127.0.0.1:${h.port}`, fingerprint: h.fingerprint}));
  if (circuit !== 'spend') {
    const swapped = [direct[0], {...direct[1], fingerprint: direct[0].fingerprint}];
    assert.ok((await ask('prove', {to: swapped})).error, 'a wrong certificate is refused');
    const steps = (await ask('prove', {to: direct})).handed_out;
    assert(steps > 0);
    for (const lie of [0, 1]) {
      const {accepted, caught} = await ask('prove', {to: direct, lie});
      assert.deepEqual([accepted, caught], [false, [lie]]);
    }
    console.error('a wrong certificate is refused, and both liars are caught');
    const r = await ask('prove', {to: direct, pause: 35_000});
    assert.deepEqual([r.accepted, r.fallbacks], [true, 0], 'helpers wait for a slow device');
    console.error('helpers waited 35 s for a slow device');
  }

  const slow = [];
  for (const [i, h] of helpers.entries()) slow.push({...direct[i], address: `127.0.0.1:${await slowLink(h.port)}`});
  console.error(`upload ${mbit} Mbit/s shared by both helpers, round trip ${rtt} ms`);
  for (let i = 0; i < pairs; i += 1) {
    for (const input of [{}, {to: slow}]) {
      const r = await ask('prove', input);
      console.log(JSON.stringify(r));
      assert.deepEqual([r.accepted, r.fallbacks], [true, 0]);
    }
  }

  if (circuit !== 'spend') {
    const unfinished = ask('prove', {to: slow});
    await new Promise((done) => setTimeout(done, 1500));
    helpers[1].child.kill();
    const r = await unfinished;
    assert(r.accepted && r.fallbacks > 0, `a helper died: ${JSON.stringify(r)}`);
    console.error(`a helper died: ${r.fallbacks} steps done alone, proof accepted, ${r.total_s} s`);
  }
} finally {
  await browser?.close();
  server.close();
  sockets.forEach((s) => s.close());
  running.forEach((c) => c.kill());
  rmSync(folder, {recursive: true});
}
console.error('PASS');
process.exit(0);
