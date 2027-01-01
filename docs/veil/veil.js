'use strict';
const $ = (id) => document.getElementById(id);
const count = (n) => n.toLocaleString('en-US');

// --- The prover and its helpers, in worker.js. ---
const worker = new Worker('worker.js');
const waiting = new Map();
let calls = 0;
worker.onmessage = ({data}) => {
  const call = waiting.get(data.id);
  waiting.delete(data.id);
  if ('error' in data) call.reject(new Error(data.error));
  else call.resolve(data.result);
};
worker.onerror = (e) => {
  for (const call of waiting.values()) call.reject(new Error(e.message || 'the worker stopped'));
  waiting.clear();
};
const ask = (step, input) => new Promise((resolve, reject) => {
  waiting.set(calls += 1, {resolve, reject});
  worker.postMessage({id: calls, step, ...input});
});

function status(id, text, bad = false) {
  $(id).textContent = text;
  $(id).classList.toggle('bad', bad);
}

let facts;

async function play(mode, statusId) {
  const buttons = [...document.querySelectorAll('.act button')];
  buttons.forEach((b) => { b.disabled = true; });
  status(statusId, 'Proving, with both helpers at work.');
  const secret = $('secret').value;
  try {
    const round = await ask('play', {secret, mode});
    show(secret, mode, round);
    status(statusId, '');
  } catch (error) {
    status(statusId, `That did not work: ${error.message}. Reload the page to start again.`, true);
    return;
  }
  buttons.forEach((b) => { b.disabled = false; });
}

function show(secret, mode, round) {
  $('plain').textContent = secret;
  $('seeds').replaceChildren(...round.seeds.map((seed) => {
    const li = document.createElement('li');
    li.textContent = seed;
    return li;
  }));
  $('seeds-note').textContent = `${round.seeds.length} random seeds of 32 bytes, drawn for this proof only. Your secret plays no part in them.`;
  paint(round.numbers);
  $('noise-note').textContent = `${count(round.sent / 32)} numbers, each your real number minus a random one. That makes them random too. One pixel is one byte, and the first ${count(round.numbers.length)} are shown. The faint upright lines are each number's top byte, which never goes above 0x73 in this field.`;

  const title = document.createElement('h3');
  const text = document.createElement('p');
  const code = document.createElement('code');
  if (round.caught.length) {
    title.textContent = `Helper ${round.caught.join(' and ')} caught.`;
    text.textContent = `Answer ${round.lie} of ${facts.handed_out} was wrong by the smallest amount there is. Your device checks the finished proof before letting it out, found it bad, and worked out who lied. Nothing was published, and the liar still knows nothing.`;
    code.textContent = 'no proof released';
  } else {
    title.textContent = round.accepted ? "Midnight's verifier accepts the proof." : 'The proof was refused.';
    text.textContent = mode === 3
      ? `Helper 2 left after ${facts.handed_out - round.fallbacks} of ${facts.handed_out} steps. Your device did the other ${round.fallbacks} itself. It took longer and nothing else changed.`
      : `An ordinary ${count(round.proof.length / 2)}-byte Midnight proof. Nothing in it says that anyone helped.`;
    code.textContent = `proof ${round.proof.slice(0, 160)}…`;
  }
  $('verdict').classList.toggle('caught', !round.accepted);
  $('verdict').replaceChildren(title, text, code);
  $('act-seen').hidden = false;
  $('act-turn').hidden = false;
  $('verdict').scrollIntoView({block: 'nearest', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth'});
}

/** One byte, one pixel. */
function paint(bytes) {
  const canvas = $('noise');
  const ctx = canvas.getContext('2d');
  const image = ctx.createImageData(canvas.width, canvas.height);
  for (let i = 0; i < canvas.width * canvas.height; i += 1) {
    const v = (bytes[i] ?? 0) / 255;
    image.data.set([20 + 170 * v, 16 + 148 * v, 40 + 215 * v, 255], 4 * i);
  }
  ctx.putImageData(image, 0, 0);
}

// --- What it is worth, from results.json. ---
const seconds = (s) => `${s < 0.1 ? s.toFixed(3) : s.toFixed(1)} s`;

function worth(r) {
  // 1 to 1000 megabits a second, evenly on a logarithmic scale.
  const mbps = 10 ** (3 * $('speed').value / 100);
  const upload = r.upload_bytes * 8 / (mbps * 1e6) + r.round_trips_s;
  const helped = r.own_work_s + upload + r.helper_s;
  $('speed-out').textContent = `${mbps < 10 ? mbps.toFixed(1) : Math.round(mbps)} megabits per second`;
  const bar = (name, total, parts) => {
    const div = document.createElement('div');
    const label = document.createElement('div');
    label.className = 'bar-label';
    const value = document.createElement('strong');
    value.textContent = seconds(total);
    label.append(name, value);
    const track = document.createElement('div');
    track.className = 'bar';
    for (const [kind, s] of parts) {
      const i = document.createElement('i');
      i.className = kind;
      i.style.width = `${100 * s / Math.max(r.alone_s, helped)}%`;
      track.append(i);
    }
    div.append(label, track);
    return div;
  };
  const key = document.createElement('div');
  key.className = 'key';
  for (const [kind, name] of [['own', "this device's work"], ['sent', 'upload and round trips'], ['gpu', r.helper_name]]) {
    const span = document.createElement('span');
    const i = document.createElement('i');
    i.className = kind;
    span.append(i, name);
    key.append(span);
  }
  $('bars').replaceChildren(
    bar('Alone', r.alone_s, [['own', r.alone_s]]),
    bar('With two helpers', helped, [['own', r.own_work_s], ['sent', upload], ['gpu', r.helper_s]]),
    key,
  );
  $('save-verdict').textContent = helped < r.alone_s
    ? `${(r.alone_s / helped).toFixed(1)} times as fast.`
    : 'At this speed it is faster to work alone.';
}

async function start() {
  const response = await fetch('results.json');
  if (!response.ok) throw new Error(`results.json: ${response.status}`);
  const r = (await response.json()).page;
  $('save-intro').textContent = r.intro;
  $('save-note').textContent = r.note;
  $('speed').addEventListener('input', () => worth(r));
  worth(r);
  facts = await ask('setup', {file: 'umbra_veil.wasm'});
  status('prove-status', `Ready. The circuit has ${count(facts.rows)} rows, and ${facts.handed_out} of its steps go to the helpers.`);
  $('prove').disabled = false;
}

$('prove-form').addEventListener('submit', (e) => {
  e.preventDefault();
  play(0, 'prove-status');
});
for (const b of document.querySelectorAll('[data-mode]')) {
  b.addEventListener('click', () => play(Number(b.dataset.mode), 'turn-status'));
}
start().catch((error) => status('prove-status', `This page could not start: ${error.message}.`, true));
