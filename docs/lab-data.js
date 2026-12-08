/* UMBRA evidence snapshot: Dec 3, 2026; see docs/evidence in the source repository. */
(function (root) {
  'use strict';
  const base = 'https://github.com/Kshot3000/UMBRA/blob/main/docs/evidence/';
  const experiments = {
    auction: {
      file: 'umbra-silent-gavel-2026-12-02.csv', source: base + 'pr3-acceptance.md',
      title: 'Silent Gavel concurrent-auction throughput', unit: 'auctions/s',
      rows: [
        { workers: 1, rate: 0.983, p50: 1021, p95: 1063, vram: 2481, active: 96, watts: 234.8 },
        { workers: 2, rate: 1.399, p50: 1423, p95: 1497, vram: 2396, active: 100, watts: 242.3 },
        { workers: 4, rate: 1.675, p50: 2382, p95: 2495, vram: 2382, active: 100, watts: 241.9 },
        { workers: 8, rate: 1.776, p50: 4528, p95: 4629, vram: 3152, active: 100, watts: 239.0 },
        { workers: 16, rate: 1.719, p50: 9063, p95: 11172, vram: 4688, active: 100, watts: 237.9 }
      ],
      cpuRows: [
        {workers: 1, rate: 0.0915, p50: 10870, p95: 11195},
        {workers: 2, rate: 0.0879, p50: 22504, p95: 25015},
        {workers: 4, rate: 0.0872, p50: 45640, p95: 49234}
      ],
      resident: {workers: 8, rate: 1.774, includingStaging: 1.765, stagingSeconds: 0.26, p50: 4495, vram: 3632},
      headers: ['Workers', 'Auctions/s', 'Service p50 (ms)', 'Service p95 (ms)', 'Peak VRAM (MiB)', 'GPU active median (%)', 'Power median (W)'],
      fields: ['workers','rate','p50','p95','vram','active','watts'],
      note: 'Offline synthetic TFHE-rs auction run on a single RTX 3090 (alien, WSL2, CUDA 13.0.88, TFHE-rs 1.8.2). LLM server off. Rates exclude key setup, client encryption, final decryption, and chain/network work. GPU: 96 jobs per worker-count setting; CPU: 24. Not a deployed UMBRA service.'
    },
    fhe: {
      file: 'umbra-tfhe-rs-latency-2026-12-02.csv', source: base + 'hermes-u2.md',
      title: 'TFHE-rs mean operation latency', unit: 'µs',
      rows: [
        {label: 'Boolean XOR', op: 'fhebool_xor', cpu: 25657.764, gpu: 11859.524, cpuP95: 26845, gpuP95: 12530, speed: 2.16},
        {label: '8-bit add', op: 'fheuint8_add', cpu: 79600.596, gpu: 38023.849, cpuP95: 81226, gpuP95: 39939, speed: 2.09},
        {label: '8-bit multiply', op: 'fheuint8_mul', cpu: 193134.080, gpu: 76739.151, cpuP95: 224437, gpuP95: 78852, speed: 2.52}
      ],
      headers: ['Operation','CPU mean (µs)','GPU mean (µs)','CPU p95 (µs)','GPU p95 (µs)','CPU/GPU speedup'], fields: ['op','cpu','gpu','cpuP95','gpuP95','speed'],
      note: 'Standalone TFHE-rs 1.8.2 on the same bedrrom machine (RTX 3090, i5-9400F): GPU under WSL2/CUDA 13.0.88; CPU under native Windows MSVC. CPU and GPU default backend configurations differ as documented. Correctness gates passed; not a measurement of UMBRA custom PBS or a guarantee for other devices.'
    },
    streams: {
      file: 'umbra-pbs-streams-2026-12-02.csv', source: base + 'hermes-u2.md',
      title: 'Batched PBS throughput (FheBool XOR)', unit: 'ops/s',
      rows: [
        {label: '512 · 1 stream', batch: 512, streams: 1, ops: 80.369, msop: 12.4426, peak: 9356, util: 94},
        {label: '512 · 4 streams', batch: 512, streams: 4, ops: 255.963, msop: 3.9068, peak: 9362, util: 100},
        {label: '512 · 8 streams', batch: 512, streams: 8, ops: 222.505, msop: 4.4943, peak: 9368, util: 100},
        {label: '512 · 16 streams', batch: 512, streams: 16, ops: 224.661, msop: 4.4511, peak: 9412, util: 99},
        {label: '2048 · 1 stream', batch: 2048, streams: 1, ops: 81.742, msop: 12.2336, peak: 9476, util: 94},
        {label: '2048 · 4 streams', batch: 2048, streams: 4, ops: 234.819, msop: 4.2586, peak: 9476, util: 100},
        {label: '2048 · 8 streams', batch: 2048, streams: 8, ops: 190.404, msop: 5.2520, peak: 9476, util: 99},
        {label: '2048 · 16 streams', batch: 2048, streams: 16, ops: 214.477, msop: 4.6625, peak: 9476, util: 99}
      ],
      cpuRows: [
        {batch: 512, ops: 52.829, msop: 18.9291},
        {batch: 2048, ops: 53.044, msop: 18.8521}
      ],
      headers: ['Configuration','Batch','Streams','GPU ops/s','ms/op','Peak VRAM (MiB)','GPU util max (%)'], fields: ['label','batch','streams','ops','msop','peak','util'],
      note: 'U2B addendum (HERMES-U2 evidence §5.1): TFHE-rs 1.8.2 FheBool XOR on the bedrrom RTX 3090 (WSL2, CUDA 13.0.88), resident 16-stream server key decompressed once in 2.583 s (residency check passed). Every timed config passed a decrypt-and-compare gate first. Batching alone did not amortize per-op cost (single-thread sweep flat at ~12 ms/op, 82–83 ops/s); throughput saturates at 4 streams and declines at 8–16. CPU comparison is single-threaded. Standalone TFHE-rs, not UMBRA custom PBS.'
    },
    ep: {
      file: 'umbra-gpu-external-product-2026-12-02.csv', source: base + 'u4.md',
      title: 'GPU external product (RGSW)', unit: 'µs/EP',
      rows: [
        {label: 'Single product', us: 723.0, rate: 1383},
        {label: 'Batched · 64', us: 185.08, rate: 5403},
        {label: 'Batched · 512', us: 154.14, rate: 6488},
        {label: 'Resident · single key', us: 288.6, rate: 3465}
      ],
      headers: ['Shape','µs per external product','External products/s'], fields: ['label','us','rate'],
      note: 'U4 Step 3 + U4R (docs/evidence/u4.md): UMBRA\u2019s own GPU external product on a single RTX 3090 (alien), gated bit-for-bit against the CPU external product (\u03bc=1, \u03bc=X\u2077, batched element 0) before timing. One RGSW key = 49,152 device bytes of distinct key data. The batched shapes re-upload the key rows once per ciphertext (at E=512 that is 24 MiB of key uploads); only the resident API (last row) uploads the key once. The resident row is the U4R resident-key shape (key uploaded once, buffers allocated once; sequential single-key products). U4R also measured the end-to-end GPU bootstrap at 328.2 ms/PBS (resident blind rotation + CPU extract/key-switch) vs the CPU prototype\u2019s ~1.40 s \u2014 replacing Step 3\u2019s derived estimate, which the measured run landed ~2.1\u00d7 slower than.'
    },
    dual: {
      file: 'umbra-dual-gpu-silent-gavel-2026-12-03.csv', source: base + 'dual-gpu.md',
      title: 'Silent Gavel on two RTX 3090s (concurrent)', unit: 'auctions/s',
      rows: [
        {label: 'GPU 0 solo · 4 workers', rate: 1.627, speedup: '', eff: ''},
        {label: 'GPU 1 solo · 4 workers', rate: 1.704, speedup: '', eff: ''},
        {label: 'GPU 0 solo · 8 workers', rate: 1.728, speedup: '', eff: ''},
        {label: 'GPU 1 solo · 8 workers', rate: 1.784, speedup: '', eff: ''},
        {label: 'Dual · 4+4 workers (best pair)', rate: 2.955, speedup: 1.73, eff: 88.7},
        {label: 'Dual · 4+4 workers (mean of 4 pairs)', rate: 2.499, speedup: 1.47, eff: 75.0},
        {label: 'Dual · 8+8 workers', rate: 2.327, speedup: 1.30, eff: 66.2}
      ],
      headers: ['Configuration', 'Auctions/s (shared clock)', 'Speedup vs faster solo card', 'Scaling efficiency (%)'], fields: ['label', 'rate', 'speedup', 'eff'],
      note: 'DUAL-1 (docs/evidence/dual-gpu.md): both RTX 3090s in alien running whole Silent Gavel auctions concurrently, each process pinned by GPU UUID with its own disposable key, host inputs, LLM server off. Every rate uses one shared clock — checked jobs divided by the union Unix window — for solo and dual layouts alike (the per-process monotonic rates in the raw JSONL run higher; the Unix windows ran +4.7% to +11.2% longer). Solo: 192 jobs per setting. Dual: 96 auctions per card, a pair counts only when all 192 outputs verify — all 14 records passed. GPU 0 faded across the four 4+4 repeats (best pair 2.955/s, mean 2.499/s); GPU 1 held its solo pace. The same evidence doc also files the historical dual-card NTT batch logs (2,410,901 products/s combined at N=1024, batch 512) — different units, not shown in this view.'
    },
    batch: {
      file: 'umbra-batched-ntt-2026-12-02.csv', source: base + 'u3-batch.md',
      title: 'Resident batched fused-NTT throughput', unit: 'products/s',
      rows: [
        {label:'1', batch:1, gpu1024:11296, gpu4096:4476, us1024:88.5, us4096:223.4, speed1024:2.99, speed4096:2.29},
        {label:'8', batch:8, gpu1024:89543, gpu4096:34930, us1024:11.2, us4096:28.6, speed1024:23.71, speed4096:17.88},
        {label:'32', batch:32, gpu1024:346452, gpu4096:140292, us1024:2.9, us4096:7.1, speed1024:91.73, speed4096:71.82},
        {label:'82', batch:82, gpu1024:903612, gpu4096:422331, us1024:1.1, us4096:2.4, speed1024:239.26, speed4096:216.19},
        {label:'128', batch:128, gpu1024:991826, gpu4096:412905, us1024:1.0, us4096:2.4, speed1024:262.61, speed4096:211.37},
        {label:'512', batch:512, gpu1024:1203273, gpu4096:491513, us1024:0.8, us4096:2.0, speed1024:318.60, speed4096:251.61}
      ],
      headers: ['N','Batch','GPU µs/product (amortized)','GPU products/s','CPU products/s (single thread)','Reported throughput multiple'],
      note: 'U3 follow-up (01257be): one RTX 3090, device-resident buffers, cudaEvents, timed batches replicate a product; the correctness gate checked eight distinct random products at both N values. These are kernel throughput figures, not per-job latency or end-to-end PBS throughput. CPU reference is single-threaded and the N=1024 baseline varied substantially across runs.'
    },
    ntt: {
      file: 'umbra-fused-ntt-2026-12-02.csv', source: base + 'u3.md',
      title: 'Fused negacyclic NTT multiplication', unit: 'µs',
      rows: [
        {label: 'N = 1024', n: 1024, cpu: 108.4, kernel: 88.3, call: 595.4, kernelSpeed: 1.23, callSpeed: 0.18},
        {label: 'N = 2048', n: 2048, cpu: 225.6, kernel: 135.8, call: 596.9, kernelSpeed: 1.66, callSpeed: 0.38},
        {label: 'N = 4096', n: 4096, cpu: 490.7, kernel: 224.5, call: 703.1, kernelSpeed: 2.19, callSpeed: 0.70}
      ],
      headers: ['N','CPU multiplication (µs)','GPU kernel-only (µs)','GPU per-call (µs)','Kernel speedup','Per-call speedup'], fields: ['n','cpu','kernel','call','kernelSpeed','callSpeed'],
      note: 'U3 custom fused CUDA kernel, same alien host and inputs; medians of 200 repetitions after warmup. Kernel-only timing uses resident buffers. The actual trait call includes allocations, transfers, and synchronization; it was slower than CPU at every tested ring size. No end-to-end FHE speedup is implied.'
    }
  };
  const presets = {
    normal: {bids: [76, 92, 54, 85, 63, 70, 37, 81], reserve: 60},
    tie: {bids: [76, 92, 54, 92, 63, 70, 37, 81], reserve: 60},
    none: {bids: [76, 92, 54, 85, 63, 70, 37, 81], reserve: 100}
  };
  // Illustrative 8-slot cleartext rule. This is not FHE, encryption or settlement.
  function evaluateAuction(bids, reserve) {
    if (!Array.isArray(bids) || bids.length !== 8 || ![...bids, reserve].every(v => Number.isInteger(v) && v >= 0 && v <= 9999)) {
      throw new RangeError('Use eight integer bids and a reserve between 0 and 9999.');
    }
    let winner = -1;
    for (let i = 0; i < bids.length; i++) if (bids[i] >= reserve && (winner === -1 || bids[i] > bids[winner])) winner = i;
    if (winner === -1) return {slot: null, price: null, tied: false};
    return {slot: winner + 1, price: bids[winner], tied: bids.filter(v => v === bids[winner]).length > 1};
  }
  function csvField(value) { const s = String(value ?? ''); return /[",\r\n]/.test(s) ? '"' + s.replace(/"/g, '""') + '"' : s; }
  function experimentCsv(name) {
    const data = experiments[name];
    if (!data) throw new RangeError('Unknown experiment');
    if (name === 'auction') {
      const header = ['Device','Input placement','Workers','Jobs per setting','Auctions/s','Auctions/s including staging','Staging seconds','Service p50 (ms)','Service p95 (ms)','Peak VRAM (MiB)','GPU active median (%)','Power median (W)'];
      const rows = [...data.rows.map(r => ['GPU','host',r.workers,96,r.rate,r.rate,0,r.p50,r.p95,r.vram,r.active,r.watts]), ...data.cpuRows.map(r => ['CPU','host',r.workers,24,r.rate,'','',r.p50,r.p95,'','','']), ['GPU','resident',data.resident.workers,96,data.resident.rate,data.resident.includingStaging,data.resident.stagingSeconds,data.resident.p50,'',data.resident.vram,'','']];
      return [header, ...rows].map(row => row.map(csvField).join(',')).join('\r\n') + '\r\n';
    }
    if (name === 'batch') { const rows = [1024,4096].flatMap(n=>data.rows.map(r=>[n,r.batch,r['us'+n],r['gpu'+n],n===1024?3777:1954,r['speed'+n]])); return [data.headers,...rows].map(row=>row.map(csvField).join(',')).join('\r\n')+'\r\n'; }
    return [data.headers, ...data.rows.map(row => data.fields.map(f => row[f]))].map(row => row.map(csvField).join(',')).join('\r\n') + '\r\n';
  }
  const api = { experiments, presets, evaluateAuction, experimentCsv };
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.UMBRA_LAB = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
