'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(process.argv[2] || 'dist');
const {experiments, presets, evaluateAuction, experimentCsv} = require(path.join(root, 'lab-data.js'));
assert.deepEqual(evaluateAuction(presets.normal.bids, presets.normal.reserve),{slot:2,price:92,tied:false});
assert.deepEqual(evaluateAuction(presets.tie.bids, presets.tie.reserve),{slot:2,price:92,tied:true});
assert.deepEqual(evaluateAuction(presets.none.bids, presets.none.reserve),{slot:null,price:null,tied:false});
assert.deepEqual(evaluateAuction([0,0,0,0,0,0,0,0],0),{slot:1,price:0,tied:true});
assert.deepEqual(evaluateAuction([0,0,0,0,100,99,0,0],100),{slot:5,price:100,tied:false});
assert.throws(()=>evaluateAuction([1,2],0),RangeError);
assert.throws(()=>evaluateAuction(presets.normal.bids,NaN),RangeError);
assert.throws(()=>evaluateAuction(presets.normal.bids.map(()=>-1),0),RangeError);
assert.equal(Math.max(...experiments.auction.rows.map(r=>r.rate)),1.776);
assert.equal((1.776/Math.max(...experiments.auction.cpuRows.map(r=>r.rate))).toFixed(1),'19.4');
assert.equal(experiments.ntt.rows[2].kernelSpeed,2.19);
assert(experiments.ntt.rows.every(r=>r.call>r.cpu));
assert.equal(experimentCsv('auction').trim().split('\n').length,10);
assert.equal(experimentCsv('fhe').trim().split('\n').length,4);
assert.equal(experimentCsv('ntt').trim().split('\n').length,4);
assert.equal(experimentCsv('batch').trim().split('\n').length,13);
assert.equal(experiments.batch.rows[5].gpu1024,1203273);
assert.equal(experiments.batch.rows[5].gpu4096,491513);
assert.equal(Math.max(...experiments.streams.rows.map(r=>r.ops)),255.963);
assert.equal(experiments.streams.rows[1].streams,4);
assert.equal(experimentCsv('streams').trim().split('\n').length,9);
assert.equal(experiments.ep.rows[2].rate,6488);
assert.equal(experiments.ep.rows[0].us,723.0);
assert.equal(experimentCsv('ep').trim().split('\n').length,5);
assert.equal(experiments.ep.rows[3].us,288.6);
assert.equal(Math.max(...experiments.dual.rows.map(r=>r.rate)),2.955);
assert.equal(experiments.dual.rows[5].rate,2.499);
assert.equal(experiments.dual.rows[4].eff,88.7);
assert.equal(experimentCsv('dual').trim().split('\n').length,8);
// index.html is the 3D home page, lab.html holds the details.
let idCount = 0, refCount = 0;
const pages = {};
for (const page of ['index.html', 'lab.html']) {
  const html = pages[page] = fs.readFileSync(path.join(root, page), 'utf8');
  const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map(m=>m[1]);
  assert.equal(ids.length, new Set(ids).size, `duplicate ID in ${page}`);
  const refs = [...html.matchAll(/\b(?:src|href)="([^"]+)"/g)].map(m=>m[1]);
  idCount += ids.length; refCount += refs.length;
  for (const ref of refs) {
    if (ref.startsWith('https://')) continue;
    const [file, anchor] = ref.split('#');
    const target = path.join(root, file || page);
    assert(fs.existsSync(target), `Missing asset ${ref} in ${page}`);
    if (anchor) assert(fs.readFileSync(target, 'utf8').includes(`id="${anchor}"`), `Unresolved anchor ${ref} in ${page}`);
  }
}
for (const sheet of ['umbra.css', 'home/home.css']) {
  const css = fs.readFileSync(path.join(root, sheet), 'utf8');
  for (const m of css.matchAll(/url\(['"]?([^'"\)]+)['"]?\)/g)) assert(fs.existsSync(path.join(root, path.dirname(sheet), m[1])), `Missing CSS asset ${m[1]}`);
}
// Old links to sections of the one-page site must still have somewhere to go.
const moved = fs.readFileSync(path.join(root, 'home/home.js'), 'utf8').match(/const old = \[([^\]]+)\]/)[1];
for (const [, id] of moved.matchAll(/'([^']+)'/g)) assert(pages['lab.html'].includes(`id="${id}"`), `Old section ${id} is not in lab.html`);
assert.match(pages['index.html'], /Research prototype/); assert.match(pages['index.html'], /not an official Midnight product/);
assert.match(pages['lab.html'],/cleartext teaching simulation/);assert.match(pages['lab.html'],/id="evaluate-auction" disabled/);
assert(!/name="bid"/.test(pages['lab.html']),'Form must never submit bid values through a default GET');
console.log(`PASS: ${idCount} unique IDs, ${refCount} anchor/asset references, all local assets, auction cases, benchmark math, CSV exports, no default bid submission.`);
