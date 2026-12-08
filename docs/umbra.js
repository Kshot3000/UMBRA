(function () {
  'use strict';
  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));
  const lab = window.UMBRA_LAB;
  if (!lab) return;
  const {experiments, presets, evaluateAuction, experimentCsv} = lab;
  const icon = name => `<svg class="icon" aria-hidden="true"><use href="#i-${name}"/></svg>`;
  const fmt = (value, digits = 0) => value.toLocaleString('en-US', {minimumFractionDigits: digits, maximumFractionDigits: digits});

  /* Responsive navigation; also expose the active section while browsing. */
  const menu = $('.menu-toggle');
  const nav = $('#main-nav');
  function closeMenu() { nav.classList.remove('is-open'); menu.setAttribute('aria-expanded', 'false'); menu.setAttribute('aria-label', 'Open navigation'); menu.querySelector('use').setAttribute('href', '#i-menu'); }
  menu.addEventListener('click', () => {
    if (menu.getAttribute('aria-expanded') === 'true') { closeMenu(); return; }
    nav.classList.add('is-open'); menu.setAttribute('aria-expanded', 'true'); menu.setAttribute('aria-label', 'Close navigation'); menu.querySelector('use').setAttribute('href', '#i-close');
  });
  nav.addEventListener('click', event => { if (event.target.closest('a')) closeMenu(); });
  document.addEventListener('keydown', event => { if (event.key === 'Escape' && menu.getAttribute('aria-expanded') === 'true') { closeMenu(); menu.focus(); } });
  document.addEventListener('click', event => { if (menu.getAttribute('aria-expanded') === 'true' && !event.composedPath().includes($('.site-header'))) closeMenu(); });
  if ('IntersectionObserver' in window) {
    const sections = $$('nav a[href^="#"]').map(a => ({a, section: $(a.getAttribute('href'))})).filter(x => x.section);
    const io = new IntersectionObserver(entries => {
      const active = entries.filter(x => x.isIntersecting).sort((a,b) => b.intersectionRatio - a.intersectionRatio)[0];
      if (!active) return;
      sections.forEach(({a,section}) => { if (section === active.target) a.setAttribute('aria-current', 'location'); else a.removeAttribute('aria-current'); });
    }, {rootMargin: '-18% 0px -45% 0px', threshold: 0});
    sections.forEach(x => io.observe(x.section));
  }
  function updateMotion() { document.documentElement.classList.toggle('motion-paused', document.hidden); }
  document.addEventListener('visibilitychange', updateMotion); updateMotion();

  /* Architecture inspection */
  const stages = [
    {kicker:'STAGE 01 · DEPLOYED ON PREVIEW', title:'Keep ciphertexts off-chain.', text:'Clients encrypt off-chain and post only a 32-byte SHA-256 digest of each ciphertext to the Compact job board. Large ciphertexts never touch the chain. Five tally commitments were posted on Midnight Preview; tying inputs to eligibility proofs is the next contract step.'},
    {kicker:'STAGE 02 · MEASURED ON GPU', title:'Evaluate without opening inputs.', text:'The worker holds evaluation keys and ciphertexts, never a client secret. It re-checks every input commitment before computing. The TFHE-rs jobs, the fused NTT kernel and the end-to-end GPU bootstrap passed recorded correctness checks; a production worker network is not yet implemented.'},
    {kicker:'STAGE 03 · DEPLOYED ON PREVIEW', title:'Bind and verify the outcome.', text:'Only the worker named when the job opened can settle it, posting the output digest and an attestation digest; the Preview run was verified through the indexer. Hashes alone do not prove correct FHE execution, and threshold decryption is still unresolved.'}
  ];
  const stageButtons = $$('.arch-stage');
  stageButtons.forEach(button => button.addEventListener('click', () => {
    const idx = Number(button.dataset.stage); const stage = stages[idx];
    stageButtons.forEach(b => b.setAttribute('aria-pressed', String(b === button)));
    $('#arch-detail-kicker').textContent = stage.kicker; $('#arch-detail-title').textContent = stage.title; $('#arch-detail-copy').textContent = stage.text;
  }));

  /* Benchmark lab. All values are a frozen evidence snapshot, not online telemetry. */
  let current = 'auction';
  const selection = {auction:3, fhe:2, ntt:2, batch:5, streams:1, ep:2};
  const tabs = $$('.bench-tabs [role="tab"]');
  const content = $('#bench-content'); const detail = $('#bench-detail');
  function table(headers, rows, label) {
    return `<div class="table-scroll" tabindex="0" role="region" aria-label="${label}"><table><thead><tr>${headers.map(h=>`<th scope="col">${h}</th>`).join('')}</tr></thead><tbody>${rows.map(row=>`<tr>${row.map((v,i)=>i===0?`<th scope="row">${v}</th>`:`<td>${v}</td>`).join('')}</tr>`).join('')}</tbody></table></div>`;
  }
  function metric(value, label) {return `<div class="record-metric"><strong>${value}</strong><small>${label}</small></div>`;}
  function record(title, metrics) {return `<div class="bench-record"><div class="bench-record-heading"><span class="mono">SELECTED RECORD</span><strong id="selected-record-title">${title}</strong></div><div class="record-metrics">${metrics.map(m=>metric(m[0],m[1])).join('')}</div></div>`;}
  function rowSelector(rows, selected) {
    return `<div class="record-selector" aria-label="Select a measured record">${rows.map((r,i)=>`<button type="button" data-record="${i}" aria-pressed="${i===selected}">${r.label}</button>`).join('')}</div>`;
  }
  function insight(kicker, number, unit, title, text, link, label) {
    return `<aside id="chart-insight" class="chart-insight" aria-live="polite"><span class="mono muted">${kicker}</span><div class="insight-big">${number} <span>${unit}</span></div><h4>${title}</h4><p>${text}</p><a class="text-link" href="${link}">${label}</a></aside>`;
  }
  function chartAuction() {
    const exp = experiments.auction; const i = selection.auction; const row = exp.rows[i]; const max = 2;
    const bars = exp.rows.map((r,j)=>`<button type="button" class="plot-bar" data-record="${j}" aria-pressed="${j===i}" aria-label="${r.workers} workers, ${r.rate.toFixed(3)} auctions per second"><span class="bar-shape" style="--bar:${r.rate/max*100}%"><span class="bar-value">${r.rate.toFixed(3)}</span></span></button>`).join('');
    const bestCPU = Math.max(...exp.cpuRows.map(r=>r.rate));
    content.innerHTML = `<div class="chart-area"><p class="mono muted">GPU THROUGHPUT · AUCTIONS / SECOND</p><h3>Independent auction workers</h3><p class="chart-sub">8 encrypted bids + reserve per job; single RTX 3090. Select a column to inspect its run.</p><div class="chart-legend"><span><i class="swatch"></i> GPU (96 jobs)</span><span><i class="swatch swatch-line"></i> Best CPU (24 jobs)</span></div><div class="chart-plot" style="--count:${exp.rows.length}"><div class="plot-axis" aria-hidden="true"><span>2.0</span><span>1.5</span><span>1.0</span><span>0.5</span><span>0</span></div><div class="plot-main"><div class="plot-bars"><div class="cpu-baseline" title="Best CPU: 0.0915 auctions/s"></div>${bars}</div><div class="plot-labels" aria-hidden="true">${exp.rows.map(r=>`<span>${r.workers}</span>`).join('')}</div></div></div><p class="chart-foot">Concurrent workers · Best CPU row: 0.0915 auctions/s</p></div>` + insight('PEAK THROUGHPUT','19.4×','vs CPU','Saturation at 8 workers','The 8-worker GPU row reached 1.776 auctions/s, versus 0.0915 auctions/s in the best paired CPU row. 16 workers added latency without increasing throughput.',exp.source,'Read acceptance report');
    const gpuTable = exp.rows.map(r=>[r.workers,r.rate.toFixed(3),fmt(r.p50),fmt(r.p95),fmt(r.vram),r.active+'%',r.watts.toFixed(1)]);
    const cpuTable = exp.cpuRows.map(r=>[r.workers,r.rate.toFixed(4),fmt(r.p50),fmt(r.p95)]);
    const resident=exp.resident;
    detail.innerHTML = `<div id="record-detail" aria-live="polite">${record(`${row.workers} ${row.workers === 1 ? 'worker' : 'workers'}`, [[row.rate.toFixed(3),'Auctions/s'],[fmt(row.p50)+' ms','Service p50'],[fmt(row.p95)+' ms','Service p95'],[fmt(row.vram)+' MiB','Peak device VRAM']])}</div><p class="selected-detail-text">Selected GPU row: ${row.active}% median GPU active · ${row.watts.toFixed(1)} W median power · ${(row.rate/bestCPU).toFixed(1)}× best CPU throughput.</p><details class="table-details"><summary>View full recorded data (GPU, CPU, and residency)</summary>${table(['Workers','Auctions/s','p50 (ms)','p95 (ms)','Peak VRAM (MiB)','GPU active','Power (W)'],gpuTable,'GPU measured records')}${table(['CPU workers','Auctions/s','p50 (ms)','p95 (ms)'],cpuTable,'CPU measured records')}<p class="details-extra">At 8 workers, resident-input GPU evaluation reached ${resident.rate} auctions/s (${resident.includingStaging} including staging), with ${resident.stagingSeconds} s initial staging and ${fmt(resident.vram)} MiB peak device VRAM. The paired host-input row achieved 1.776 auctions/s. Staging did not measurably improve this workload. Separate LLM-resident runs are documented in the source report; their results are not blended with this quiet-host set.</p></details>`;
    $('#bench-note').textContent = exp.note;
  }
  function comparisonPlot(exp, series, max, selected, aria) {
    return `<div class="chart-legend">${series.map(s=>`<span><i class="swatch swatch-${s.cls}"></i>${s.label}</span>`).join('')}</div><div class="comparison-chart" aria-label="${aria}">${exp.rows.map(r=>`<div class="comparison-row"><span class="comparison-label">${r.label}</span><div class="comparison-group">${series.map(s=>`<div class="comparison-line" aria-label="${r.label} ${s.label}: ${s.format(r[s.key])}"><div class="track"><span class="fill ${s.cls}" style="--bar:${r[s.key]/max*100}%"></span></div><span class="measurement">${s.format(r[s.key])}</span></div>`).join('')}</div></div>`).join('')}</div>${rowSelector(exp.rows, selected)}`;
  }
  function chartFhe() {
    const exp = experiments.fhe; const i = selection.fhe; const row = exp.rows[i]; const ms = v => (v/1000).toFixed(2)+' ms';
    content.innerHTML = `<div class="chart-area"><p class="mono muted">TFHE-rs · LOWER LATENCY IS BETTER</p><h3>Mean operation latency</h3><p class="chart-sub">Paired runs on the bedrrom RTX 3090 rig. Select an operation for the measured record.</p>${comparisonPlot(exp,[{key:'cpu',cls:'cpu',label:'CPU',format:ms},{key:'gpu',cls:'gpu',label:'GPU',format:ms}],200000,i,'Mean operation latency in milliseconds')}</div>`+insight('8-BIT MULTIPLICATION','2.52×','faster','GPU vs paired CPU','Standalone TFHE-rs performed faster for all three reported operations. GPU runs used WSL2; CPU runs used native Windows. Backend configurations differ as documented.',exp.source,'Read HERMES-U2 evidence');
    detail.innerHTML = `<div id="record-detail" aria-live="polite">${record(row.label, [[ms(row.cpu),'CPU mean'],[ms(row.gpu),'GPU mean'],[ms(row.gpuP95),'GPU p95'],[row.speed.toFixed(2)+'×','Mean speedup']])}</div><details class="table-details"><summary>View full measured latency values (µs)</summary>${table(['Operation','CPU mean (µs)','GPU mean (µs)','CPU p95 (µs)','GPU p95 (µs)','Speedup'],exp.rows.map(r=>[r.op,fmt(r.cpu,3),fmt(r.gpu,3),fmt(r.cpuP95,3),fmt(r.gpuP95,3),r.speed.toFixed(2)+'×']),'TFHE-rs latency measurements')}</details>`;
    $('#bench-note').textContent = exp.note;
  }
  function chartNtt() {
    const exp = experiments.ntt; const i = selection.ntt; const row = exp.rows[i]; const us = v => v.toFixed(1)+' µs';
    content.innerHTML = `<div class="chart-area"><p class="mono muted">CUSTOM FUSED NTT · LOWER LATENCY IS BETTER</p><h3>Negacyclic multiplication</h3><p class="chart-sub">Same host, same inputs. Select a polynomial ring size to inspect the record.</p>${comparisonPlot(exp,[{key:'cpu',cls:'cpu',label:'CPU',format:us},{key:'kernel',cls:'kernel',label:'GPU kernel-only',format:us},{key:'call',cls:'call',label:'GPU per-call',format:us}],800,i,'Median NTT multiplication latency in microseconds')}</div>`+insight('N = 4096 KERNEL','2.19×','kernel-only','Fast kernel, costly transfers','At N = 4096, the kernel took 224.5 µs versus CPU 490.7 µs. But the current GPU call took 703.1 µs including allocations and transfers. Resident batched execution is the next engineering target.',exp.source,'Read U3 timing report');
    detail.innerHTML = `<div id="record-detail" aria-live="polite">${record(row.label, [[us(row.cpu),'CPU median'],[us(row.kernel),'GPU kernel-only'],[us(row.call),'GPU per-call'],[row.kernelSpeed.toFixed(2)+'×','Kernel speedup']])}</div><p class="selected-detail-text">Actual per-call speedup vs CPU: ${row.callSpeed.toFixed(2)}× (slower than CPU). The kernel correctness gate passed bit-for-bit.</p><details class="table-details"><summary>View full recorded NTT timings</summary>${table(['N','CPU (µs)','GPU kernel (µs)','GPU call (µs)','Kernel speedup','Per-call speedup'], exp.rows.map(r=>[r.n,r.cpu.toFixed(1),r.kernel.toFixed(1),r.call.toFixed(1),r.kernelSpeed.toFixed(2)+'×',r.callSpeed.toFixed(2)+'×']),'Custom fused NTT measured latencies')}</details>`;
    $('#bench-note').textContent = exp.note;
  }
  function chartBatch() {
    const exp=experiments.batch; const i=selection.batch; const row=exp.rows[i];
    const compact=v=>v>=1000000?(v/1000000).toFixed(2)+'M':(v/1000).toFixed(1)+'k';
    content.innerHTML=`<div class="chart-area"><p class="mono muted">RESIDENT BATCHED CUDA · PRODUCTS / SECOND</p><h3>Fill the GPU, not one SM</h3><p class="chart-sub">Select a batch size. Values are measured kernel throughput at two ring sizes, not individual product latency.</p>${comparisonPlot(exp,[{key:'gpu1024',cls:'gpu',label:'N = 1024',format:compact},{key:'gpu4096',cls:'call',label:'N = 4096',format:compact}],1250000,i,'GPU polynomial products per second by batch size')}</div>` + insight('BATCH 512 · N = 1024','1.20M','products/s','Batched kernel throughput','At 512 products per batch, N=1024 reached 1,203,273 products/s and N=4096 reached 491,513 products/s. Buffers were resident. CPU comparison is a single-threaded reference; the N=1024 baseline varied between runs.',exp.source,'Read batched kernel evidence');
    const rows=[1024,4096].flatMap(n=>exp.rows.map(r=>[n,r.batch,r['us'+n].toFixed(1),fmt(r['gpu'+n]),fmt(n===1024?3777:1954),r['speed'+n].toFixed(2)+'×']));
    detail.innerHTML=`<div id="record-detail" aria-live="polite">${record('Batch '+row.batch,[[fmt(row.gpu1024),'N=1024 products/s'],[fmt(row.gpu4096),'N=4096 products/s'],[row.us1024.toFixed(1)+' µs','N=1024 / product¹'],[row.us4096.toFixed(1)+' µs','N=4096 / product¹']])}</div><p class="selected-detail-text">¹ Batch time divided by product count; not single-product latency. No PBS or whole-application speedup is claimed.</p><details class="table-details"><summary>View all 12 batched kernel measurements</summary>${table(['N','Batch','GPU µs/product¹','GPU products/s','CPU products/s','Throughput multiple'],rows,'Recorded batched fused NTT throughput')}<p class="details-extra">The N=1024 CPU reference was slower in the batch-probe session than in U3. Kernel throughput is the reliable headline; relative speed depends on the baseline. The batch probe is not a full external product or PBS evaluation.</p></details>`;
    $('#bench-note').textContent=exp.note;
  }
  function chartStreams() {
    const exp = experiments.streams; const i = selection.streams; const row = exp.rows[i];
    const cpu = exp.cpuRows.find(r=>r.batch===row.batch);
    content.innerHTML = `<div class="chart-area"><p class="mono muted">TFHE-rs PBS · BATCHED THROUGHPUT</p><h3>Streams saturate at four</h3><p class="chart-sub">FheBool XOR with a resident server key on the bedrrom RTX 3090. Batching alone left per-op cost flat; concurrency is the lever. Select a configuration for the measured record.</p>${comparisonPlot(exp,[{key:'ops',cls:'gpu',label:'GPU ops/s',format:v=>v.toFixed(1)}],280,i,'GPU PBS operations per second by batch and stream count')}</div>`+insight('SATURATION POINT','255.963','ops/s','4 streams, batch 512','One stream sat at ~80 ops/s at any batch size. Four streams reached 255.963 ops/s at 100% GPU utilization — 4.85× the paired CPU row. Eight and sixteen streams went backwards.',exp.source,'Read U2B evidence (§5.1)');
    detail.innerHTML = `<div id="record-detail" aria-live="polite">${record(row.label, [[row.ops.toFixed(3),'GPU ops/s'],[row.msop.toFixed(2)+' ms','Per-op mean'],[fmt(row.peak)+' MiB','Peak VRAM'],[row.util+'%','GPU util max']])}</div><p class="selected-detail-text">Selected row vs paired CPU (${cpu.ops} ops/s, single thread): ${(row.ops/cpu.ops).toFixed(2)}× throughput.</p><details class="table-details"><summary>View full recorded stream sweep</summary>${table(['Configuration','Batch','Streams','GPU ops/s','ms/op','Peak VRAM (MiB)','GPU util max'],exp.rows.map(r=>[r.label,r.batch,r.streams,r.ops.toFixed(3),r.msop.toFixed(4),fmt(r.peak),r.util+'%']),'Batched PBS stream sweep measurements')}${table(['CPU batch','CPU ops/s','CPU ms/op'],exp.cpuRows.map(r=>[r.batch,r.ops.toFixed(3),r.msop.toFixed(4)]),'CPU comparison rows')}<p class="details-extra">The 16-stream resident key footprint was 8,767 MiB; the whole sweep peaked at 9,476 MiB (38.6% of the card). Key decompressed exactly once in 2.583 s.</p></details>`;
    $('#bench-note').textContent = exp.note;
  }
  function chartEp() {
    const exp = experiments.ep; const i = selection.ep; const row = exp.rows[i];
    content.innerHTML = `<div class="chart-area"><p class="mono muted">UMBRA GPU · RGSW EXTERNAL PRODUCT</p><h3>The PBS building block, on our own kernel</h3><p class="chart-sub">Single RTX 3090 (alien). Gated bit-for-bit against the CPU external product before any timing. Select a shape for the measured record.</p>${comparisonPlot(exp,[{key:'rate',cls:'gpu',label:'External products/s',format:v=>fmt(v)}],7000,i,'GPU external products per second by shape')}</div>`+insight('RESIDENT · U4R','328.2','ms/PBS','End-to-end GPU bootstrap, measured','The resident EP API (U4R) keeps the bootstrapping key on the card (48 MiB, uploaded once) and measured the full GPU bootstrap end to end at 328.2 ms — about 4.3× the CPU prototype (~1.40 s), and ~2.1× slower than Step 3\'s derived estimate, which the measurement retires. Resident single-key products run 288.6 µs/EP vs 395.3 µs per-call in the same run.',exp.source,'Read U4 evidence (U4R)');
    detail.innerHTML = `<div id="record-detail" aria-live="polite">${record(row.label, [[row.us.toFixed(2)+' µs','Per external product'],[fmt(row.rate),'External products/s']])}</div><p class="selected-detail-text">Correctness gate: GPU result identical to the CPU external product, bit-for-bit (μ=1, μ=X⁷, batched element 0). One RGSW key is 49,152 device bytes.</p><details class="table-details"><summary>View full recorded external-product data</summary>${table(['Shape','µs per external product','External products/s'],exp.rows.map(r=>[r.label,r.us.toFixed(2),fmt(r.rate)]),'GPU external product measurements')}<p class="details-extra">Derived estimate, labelled as such in the evidence: at 154.14 µs/EP, the prototype's 1,024-product blind rotation derives to ~158 ms per bootstrap vs the CPU prototype's measured ~1.4 s (~9×). A measured end-to-end GPU bootstrap is U4R's job — this estimate is not presented as a measurement.</p></details>`;
    $('#bench-note').textContent = exp.note;
  }
  function renderBench(preserveDetails = false) {
    const previousOpen = preserveDetails && $('.table-details', detail)?.open;
    if (current === 'auction') chartAuction(); else if (current === 'fhe') chartFhe(); else if (current === 'ntt') chartNtt(); else if (current === 'streams') chartStreams(); else if (current === 'ep') chartEp(); else chartBatch();
    if (previousOpen) $('.table-details', detail).open = true;
  }
  function chooseTab(name, focus = false) {
    if (!experiments[name]) return; current = name;
    tabs.forEach(t=>{const selected=t.dataset.tab===name;t.setAttribute('aria-selected',String(selected));t.tabIndex=selected?0:-1;if(selected&&focus)t.focus();});
    $('#bench-view').setAttribute('aria-labelledby','tab-'+name); renderBench();
  }
  tabs.forEach((tab,idx)=>{
    tab.addEventListener('click',()=>chooseTab(tab.dataset.tab));
    tab.addEventListener('keydown',e=>{let next=idx;if(e.key==='ArrowRight')next=(idx+1)%tabs.length;else if(e.key==='ArrowLeft')next=(idx+tabs.length-1)%tabs.length;else if(e.key==='Home')next=0;else if(e.key==='End')next=tabs.length-1;else return;e.preventDefault();chooseTab(tabs[next].dataset.tab,true);});
  });
  $$('[data-bench-target]').forEach(link=>link.addEventListener('click',()=>chooseTab(link.dataset.benchTarget)));
  content.addEventListener('click',event=>{
    const button=event.target.closest('[data-record]'); if(!button)return;
    const idx=Number(button.dataset.record); if(!Number.isInteger(idx)||!experiments[current].rows[idx])return;
    const hadFocus=document.activeElement===button; selection[current]=idx; renderBench(true);
    if(hadFocus) $(`[data-record="${idx}"]`,content)?.focus({preventScroll:true});
  });
  $('#download-data').addEventListener('click',()=>{
    const blob=new Blob([experimentCsv(current)],{type:'text/csv;charset=utf-8'});
    const url=URL.createObjectURL(blob); const a=document.createElement('a'); a.href=url; a.download=experiments[current].file; document.body.appendChild(a); a.click(); a.remove(); setTimeout(()=>URL.revokeObjectURL(url),1500);
  });
  renderBench();

  /* Synthetic local auction. Always cleartext, never a blockchain or crypto operation. */
  const form=$('#auction-form'); const bids=$$('input[data-bid]',form); const reserve=$('#reserve'); const result=$('#auction-result');
  const presetButtons=$$('[data-preset]');
  function clearWinner(){bids.forEach(input=>input.closest('label').classList.remove('winner'));}
  function resetResult(){clearWinner();result.className='auction-result';result.innerHTML=`<div class="result-icon">${icon('cube')}</div><div><span class="mono muted">OUTPUT · READY</span><p>Evaluate the sample bids to show the winning slot and price.</p></div>`;}
  presetButtons.forEach(button=>button.addEventListener('click',()=>{
    const preset=presets[button.dataset.preset];bids.forEach((input,i)=>input.value=preset.bids[i]);reserve.value=preset.reserve;
    presetButtons.forEach(b=>b.setAttribute('aria-pressed',String(b===button)));resetResult();
  }));
  form.addEventListener('input',()=>{presetButtons.forEach(b=>b.setAttribute('aria-pressed','false'));resetResult();});
  form.addEventListener('submit',event=>{
    event.preventDefault(); if(!form.reportValidity())return; const answer=evaluateAuction(bids.map(input=>input.valueAsNumber),reserve.valueAsNumber);clearWinner();
    if(answer.slot===null){result.className='auction-result is-empty';result.innerHTML=`<div class="result-icon">${icon('info')}</div><div><span class="mono muted">OUTPUT · NO WINNER</span><p>No bid meets the reserve. The simulated auction has no qualifying winner.</p></div>`;return;}
    bids[answer.slot-1].closest('label').classList.add('winner');result.className='auction-result is-success';result.innerHTML=`<div class="result-icon">${icon('check')}</div><div><span class="mono muted">OUTPUT · WINNER SELECTED</span><p>Slot <span class="result-num">${String(answer.slot).padStart(2,'0')}</span> wins at <span class="result-num">${fmt(answer.price)}</span>. ${answer.tied?'The earliest accepted slot wins the tie.':'Highest qualifying bid.'}</p></div>`;
  });

  $('#evaluate-auction').disabled = false;

  /* Copy developer instructions; tell the truth if access to clipboard is denied. */
  $('#copy-code').addEventListener('click', async()=>{
    const text=$('#quickstart').innerText;const feedback=$('#copy-feedback');
    try {if(!navigator.clipboard?.writeText)throw new Error('Clipboard unavailable');await navigator.clipboard.writeText(text);feedback.textContent='Quickstart copied.';}
    catch {const range=document.createRange();range.selectNodeContents($('#quickstart'));const chosen=window.getSelection();chosen?.removeAllRanges();chosen?.addRange(range);feedback.textContent='Clipboard unavailable here. Commands selected for manual copy.';}
  });
})();
