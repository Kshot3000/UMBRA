'use strict';
const $ = (id) => document.getElementById(id);
const NAMES = ['nobody', 'Ana', 'Ben', 'Cleo'];
const GAME = {bidders: 3, bits: 6, reserve: 10};
const count = (n) => n.toLocaleString('en-US');
const still = matchMedia('(prefers-reduced-motion: reduce)');
const pause = (ms) => new Promise((done) => setTimeout(done, still.matches ? 0 : ms));

// --- The auction, in worker.js. ---
let worker;
let calls = 0;
const waiting = new Map();
function ask(step, input = {}, progress = () => {}) {
  if (!worker) {
    worker = new Worker('worker.js');
    worker.onmessage = ({data}) => {
      const call = waiting.get(data.id);
      if ('done' in data) return call.progress(data.done);
      waiting.delete(data.id);
      if ('error' in data) call.reject(new Error(data.error));
      else call.resolve(data.result);
    };
    worker.onerror = (e) => {
      for (const call of waiting.values()) call.reject(new Error(e.message || 'the worker stopped'));
      waiting.clear();
    };
  }
  return new Promise((resolve, reject) => {
    waiting.set(++calls, {resolve, reject, progress});
    worker.postMessage({id: calls, step, ...input});
  });
}

function status(id, text, bad = false) {
  $(id).textContent = text;
  $(id).classList.toggle('bad', bad);
}

/** Runs `work` with the page's buttons off, and says so if it fails. */
async function busy(id, work) {
  const buttons = [...document.querySelectorAll('.act button')];
  buttons.forEach((b) => { b.disabled = true; });
  try {
    await work();
  } catch (error) {
    status(id, `That did not work: ${error.message}. Reload the page to start again.`, true);
    return;
  }
  buttons.forEach((b) => { b.disabled = false; });
}

let facts;
let costs;
let truth;

// --- Bids. ---
async function start() {
  if (typeof WebAssembly !== 'object' || typeof Worker !== 'function') {
    throw new Error('this browser has no WebAssembly');
  }
  [facts, costs] = await Promise.all([
    ask('setup', GAME),
    fetch('costs.json').then((r) => {
      if (!r.ok) throw new Error(`costs.json: ${r.status}`);
      return r.json();
    }),
  ]);
  $('numbers').textContent = count(facts.numbers);
  status('bids-status', `Keys are ready. The key you compute with is ${Math.round(facts.key_bytes / 1e6)} MB.`);
}

$('bids-form').addEventListener('submit', (event) => {
  event.preventDefault();
  const bids = [...$('bids-form').querySelectorAll('input')].map((i) => Number(i.value));
  busy('run-status', async () => {
    ['act-lie', 'act-court'].forEach((id) => { $(id).hidden = true; });
    const sealed = await ask('seal', {bids});
    $('sealed').replaceChildren(...sealed.map((hex, i) => {
      const li = document.createElement('li');
      const [name, code, size] = ['b', 'code', 'span'].map((tag) => document.createElement(tag));
      name.textContent = NAMES[i + 1];
      code.textContent = hex;
      size.textContent = `${facts.bid_bytes / 1024} KB`;
      li.append(name, code, size);
      return li;
    }));
    $('sealed').hidden = false;
    await run();
  });
});

// --- The run. ---
async function run() {
  $('gates').replaceChildren(...Array.from({length: facts.gates}, () => document.createElement('i')));
  $('act-run').hidden = false;
  $('act-run').scrollIntoView({block: 'start'});
  const started = performance.now();
  truth = await ask('compute', {}, (done) => {
    $('gates').children[done - 1].classList.add('on');
    status('run-status', `Gate ${done} of ${facts.gates}`);
  });
  const seconds = ((performance.now() - started) / 1000).toFixed(1);
  status('run-status', `Done in ${seconds} seconds: ${count(facts.numbers)} numbers, and you could not read one of them.`);
  $('act-lie').hidden = false;
}

// --- The claim. ---
const random = (n) => crypto.getRandomValues(new Uint32Array(1))[0] % n;

$('rig-form').addEventListener('submit', (event) => {
  event.preventDefault();
  claim({rig: true, winner: Number($('rig-winner').value), price: Number($('rig-price').value)});
});
$('tamper').addEventListener('click', () => claim({
  gate: random(facts.gates), step: random(facts.steps), page: random(facts.pages), word: random(facts.words), by: 1,
}));
$('behave').addEventListener('click', () => claim(null));

function claim(lie) {
  busy('lie-status', async () => {
    $('act-court').hidden = true;
    $('verdict').hidden = true;
    status('lie-status', 'Computing what you will announce.');
    const trial = await ask('claim', {lie}, (done) => status('lie-status', `Your version: gate ${done} of ${facts.gates}`));
    const {winner, price} = trial.answer;
    const says = winner ? `${NAMES[winner]} wins at ${price}` : 'nobody wins';
    status('lie-status', `Announced. Opened by the key holder, your answer reads: ${says}.`);
    await hearing(lie, trial);
  });
}

// --- The dispute. ---
// What each kind of wrong number is, and the emulated dispute that ends in one.
const KINDS = {
  half: ['a half-transformed digit', 'a worker lies about a digit at the start of a segment'],
  product: ['a product with the key', 'a worker lies about a product with the key'],
  half_back: ['a product, half transformed back', 'a worker lies about a half-inverted product'],
  accumulator: ['a number of the ciphertext after the step', 'a worker lies about an accumulator word'],
};
const NOBODY = 'an honest worker, nobody objects';

function row(what, who, left, cost) {
  const tr = document.createElement('tr');
  const first = document.createElement('td');
  first.append(what);
  const small = document.createElement('small');
  small.textContent = who;
  first.append(small);
  const cells = [left, count(cost.bytes), `${(100 * cost.mem / costs.limits.maxTxExMem).toFixed(1)}%`, `${(cost.fee / 1e6).toFixed(2)} ada`];
  tr.append(first, ...cells.map((text) => {
    const td = document.createElement('td');
    td.textContent = text;
    return td;
  }));
  $('txs').append(tr);
}

const SVG = 'http://www.w3.org/2000/svg';
function shape(tag, attributes, text) {
  const node = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attributes)) node.setAttribute(k, v);
  if (text) node.textContent = text;
  return node;
}

/** The rungs of the ladder: each one is a single cell of the one above. */
const BAR = 26;
const RUNG = 88;
let above = null;
let full;
function rung(level, cells, hit, label) {
  const svg = $('zoom-svg');
  const top = level * RUNG + 26;
  svg.setAttribute('viewBox', `0 0 ${full} ${top + BAR + 4}`);
  const g = shape('g', {class: 'rung'});
  const step = full / cells;
  if (above) {
    const {x, width, bottom} = above;
    g.append(shape('path', {class: 'beam', d: `M${x} ${bottom}h${width}L${full} ${top}H0z`}));
  }
  const gap = step > 6 ? 1.5 : step > 3 ? 0.8 : 0.3;
  let d = '';
  for (let i = 0; i < cells; i++) d += `M${(i * step).toFixed(2)} ${top}h${(step - gap).toFixed(2)}v${BAR}h${(gap - step).toFixed(2)}z`;
  g.append(shape('path', {class: 'cell', d}));
  above = null;
  if (hit !== null) {
    const width = Math.max(step - gap, 3);
    const x = Math.min(hit * step, full - width);
    g.append(shape('rect', {class: 'hit', x, y: top - 3, width, height: BAR + 6}));
    above = {x, width, bottom: top + BAR + 3};
  }
  g.append(shape('text', {x: 0, y: top - 9}, label));
  svg.append(g);
}

async function hearing(lie, trial) {
  const {end} = trial;
  const [kind, played] = end ? KINDS[end.kind] : [null, NOBODY];
  const steps = costs.cases.find((c) => c.what === played).steps;
  $('txs').replaceChildren();
  $('zoom-svg').replaceChildren();
  $('court-title').textContent = end ? 'The dispute' : 'Nobody objects';
  $('court-intro').textContent = end
    ? 'Somebody else ran the auction too and got another hash. They put up 100 ada and dispute yours. From here on you have to show your work, one level at a time.'
    : 'Somebody else ran the auction too and got the same hash, digit for digit. There is nothing to point at.';
  $('zoom-caption').textContent = '';
  $('act-court').hidden = false;
  above = null;
  full = $('zoom').clientWidth; // one unit is one pixel, on any screen
  $('act-court').scrollIntoView({block: 'start'});

  const all = count(facts.numbers);
  row('Announce the result', 'You, with a bond of 500 ada', all, steps[1]);
  if (!end) {
    rung(0, facts.gates, null, `${facts.gates} gates, all the same`);
    row('The window closes', 'You get your bond back and the fee', 'none', steps[2]);
    verdictHonest(trial);
    return;
  }
  const perGate = facts.numbers / facts.gates;
  const perSegment = 8 * facts.pages * facts.words;
  const acts = [
    ['Dispute it', 'Challenger, with 100 ada', all],
    ['Show the hash of every gate', 'You', all],
    ['Point at a gate', 'Challenger', count(perGate), () => rung(0, facts.gates, end.gate, `${facts.gates} gates: number ${end.gate + 1} differs`)],
    ['Show that gate, 8 steps at a time', 'You', count(perGate)],
    ['Point at 8 steps', 'Challenger', count(perSegment), () => rung(1, 100, end.segment - 1, `100 parts of that gate: number ${end.segment}`)],
    ['Show the hash of every polynomial in them', 'You', count(perSegment)],
    ['Point at a polynomial', 'Challenger', count(facts.words), () => rung(2, 8 * facts.pages, end.page, `${8 * facts.pages} polynomials in it: number ${end.page + 1}`)],
    ['Show that polynomial', 'You', count(facts.words), () => rung(3, facts.words, end.word, `${facts.words} numbers in it: number ${end.word + 1} is wrong`)],
    ['Prove one number wrong', 'Challenger. The contract works it out again', '1'],
  ];
  for (const [i, [what, who, left, draw]] of acts.entries()) {
    await pause(550);
    row(what, who, left, steps[i + 2]);
    if (draw) draw();
  }
  $('zoom-caption').textContent = `From ${all} numbers to one. Each bar is the red cell of the bar above it.`;
  await pause(400);
  const fees = steps.slice(2).reduce((sum, s) => sum + s.fee, 0) / 1e6;
  verdictCaught(lie, trial, kind, fees);
}

function verdict(caught, title, paragraphs, pairs) {
  const box = $('verdict');
  box.className = caught ? 'verdict caught' : 'verdict';
  const h3 = document.createElement('h3');
  h3.textContent = title;
  const dl = document.createElement('dl');
  for (const [name, value, wrong] of pairs) {
    const [dt, dd] = [document.createElement('dt'), document.createElement('dd')];
    dt.textContent = name;
    dd.textContent = value;
    if (wrong) dd.className = 'wrong';
    dl.append(dt, dd);
  }
  const again = document.createElement('button');
  again.className = 'button button-primary';
  again.type = 'button';
  again.textContent = caught ? 'Try another lie' : 'Now try to cheat';
  again.addEventListener('click', () => $('act-lie').scrollIntoView({block: 'start'}));
  const actions = document.createElement('div');
  actions.className = 'actions';
  actions.append(again);
  box.replaceChildren(h3, ...paragraphs.map((text) => {
    const p = document.createElement('p');
    p.textContent = text;
    return p;
  }), dl, actions);
  box.hidden = false;
}

function verdictCaught(lie, {end, answer}, kind, fees) {
  const real = truth.winner ? `${NAMES[truth.winner]} at ${truth.price}` : 'nobody';
  const same = answer.winner === truth.winner && answer.price === truth.price;
  const about = lie.rig
    ? `The real winner is ${real}. Your bond of 500 ada is gone: 250 to the challenger, 250 to the Cardano treasury. The job is open again for somebody else.`
    : `${same ? 'The auction would even have come out the same' : 'That one number was enough to change the answer'}, but it was not what the circuit computes, so the bond is gone: 250 ada to the challenger, 250 to the Cardano treasury.`;
  verdict(true, 'Caught.', [about], [
    ['Where', `gate ${end.gate + 1}, step ${end.step + 1}, ${kind}`],
    ['You wrote', count(end.wrote), true],
    ['It comes to', count(end.right)],
    ['Fees of the dispute', `${fees.toFixed(2)} ada over ${2 + 7} transactions`],
  ]);
}

function verdictHonest(trial) {
  const real = truth.winner ? `${NAMES[truth.winner]} wins at ${truth.price}` : 'Nobody bid above the reserve';
  verdict(false, 'Your result stands.', [
    `${real}. The other bids stay sealed for everybody without the key.`,
  ], [['Your hash', trial.claimed], ['Their hash', trial.honest]]);
}

busy('bids-status', start);
