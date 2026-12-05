'use strict';
const $=s=>document.querySelector(s), $$=s=>[...document.querySelectorAll(s)];
const titles={overview:'Command center',tally:'Tally demo',compute:'Compute laboratory',network:'Midnight Preview',jobs:'Job board',evidence:'Evidence vault',posture:'Security posture',setup:'Setup & safety'};
let session=null,state=null,net=null,selectedGpu='',activeView='overview',pendingRun=null,toastTimer=null,networkBusy=false,lastLogs='',statusBusy=false;
function setText(id,text){const e=document.getElementById(id);if(e)e.textContent=text;}
function toast(message){const e=$('#toast');e.textContent=message;e.classList.add('show');clearTimeout(toastTimer);toastTimer=setTimeout(()=>e.classList.remove('show'),4500);}
function showView(view){if(!titles[view]||!document.getElementById(view))view='overview';activeView=view;$$('.view').forEach(el=>el.classList.toggle('active',el.id===view));$$('.nav').forEach(el=>{el.classList.toggle('active',el.dataset.view===view);el.setAttribute('aria-current',el.dataset.view===view?'page':'false')});setText('heading',titles[view]);if(location.hash!=='#'+view)history.replaceState(null,'','#'+view);window.scrollTo({top:0,behavior:'instant'});}
$$('[data-view]').forEach(b=>b.addEventListener('click',()=>showView(b.dataset.view)));window.addEventListener('hashchange',()=>showView(location.hash.slice(1)));showView(location.hash.slice(1)||'overview');
$('#network-badge').addEventListener('click',()=>showView('network'));
$('#motion').addEventListener('click',()=>{const paused=document.body.classList.toggle('motion-paused');$('#motion').setAttribute('aria-pressed',String(paused));$('#motion').innerHTML=paused?'▶ <span>Motion</span>':'Ⅱ <span>Motion</span>';});
document.addEventListener('visibilitychange',()=>{document.body.classList.toggle('hidden',document.hidden);if(!document.hidden){poll();refreshNetwork()}});
async function api(path,options={}){
 const controller=new AbortController();const timeout=setTimeout(()=>controller.abort(),path==='/api/preview'?34000:12000);
 try{const res=await fetch(path,{...options,signal:controller.signal,cache:'no-store'});const value=await res.json();if(!res.ok)throw new Error(value.error||'Request failed');return value;}finally{clearTimeout(timeout);}
}
function format(v,digits=0){return typeof v==='number'&&Number.isFinite(v)?v.toLocaleString('en-US',{maximumFractionDigits:digits}):'—'}
function el(tag,cls,text){const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;}
function renderGpu(devices){const list=$('#gpu-list');list.replaceChildren();
 if(!devices.length)list.append(el('p','muted','No NVIDIA telemetry available on this execution host. CUDA is not assumed. CPU path is explicit.'));
 for(const g of devices){
  const card=el('div','gpu-row'),head=el('div','gpu-row-top'),meter=el('div','meter'),bar=el('span'),metrics=el('div','gpu-metrics');
  head.append(el('strong','',g.name),el('small','','GPU '+g.index+' · '+(g.util==null?'util unavailable':format(g.util)+'% active')));
  const ratio=g.total&&g.used!=null?Math.max(0,Math.min(100,g.used/g.total*100)):0;bar.style.width=ratio+'%';meter.append(bar);
  metrics.append(el('span','',format(g.used)+' / '+format(g.total)+' MiB'),el('span','',format(g.temp)+' °C'),el('span','',format(g.watts,1)+' W'));
  card.append(head,meter,metrics);list.append(card);
 }
 setText('gpu-count',devices.length+' detected');setText('device-state',devices.length+' NVIDIA devices');
 const select=$('#gpu-select');const chosen=selectedGpu;select.replaceChildren(el('option','','Select detected GPU'));select.firstChild.value='';
 for(const g of devices){const opt=el('option','','GPU '+g.index+' · '+g.name);opt.value=g.uuid;select.append(opt);}
 selectedGpu=devices.some(g=>g.uuid===chosen)?chosen:'';select.value=selectedGpu;
}
$('#gpu-select').addEventListener('change',e=>{selectedGpu=e.target.value;updateButtons();});
function updateButtons(){const ready=state?.repo?.ready&&state?.repo?.cargo&&session;const busy=state?.current?.state==='running';$$('[data-run]').forEach(b=>{const gpu=['gpu-tests','ntt','pbs','probe','gavel-gpu','tfhe-gpu'].includes(b.dataset.run);b.disabled=!ready||busy||(gpu&&!selectedGpu);b.title=!ready?'Check Setup: local repo and Cargo required':gpu&&!selectedGpu?'Select GPU in Compute Lab':busy?'A job is running':'';});$('#stop-job').disabled=!busy;}
function renderState(s){state=s;setText('local-state','Console online');$('.status-dot').classList.add('ready');renderGpu(s.gpus||[]);setText('repo-path',s.repo.path);setText('repo-commit',(s.repo.commit||'Unavailable')+(s.repo.dirty?' · tracked changes':''));
 setText('cargo-state',s.repo.cargo?'Cargo found':'Cargo not detected');setText('poll-status','Local snapshot · '+new Date(s.time).toLocaleTimeString());setText('last-updated','Updated '+new Date(s.time).toLocaleTimeString());
 setText('machine-host',s.host?.name||'Unknown');setText('host-platform',s.host?.platform||'Unknown');setText('driver-version',s.host?.driver||'Unavailable');setText('backend-probe',(s.backend?.label||'Not probed')+(s.backend?.gpu?' · '+s.backend.gpu.slice(0,12)+'…':''));setText('parameter-label','v1 · N=1024 · teaching parameters only');
 const current=s.current;setText('job-status',current?current.state:'Idle');$('#job-status').className='tag '+(current?.state==='passed'?'green-text':current?.state==='failed'?'amber-text':'');
 setText('job-info',current?current.title+' · '+(current.host||'host unknown')+' / '+(current.environment||'environment unknown')+' · '+(current.gpu?'CUDA requested (pinned)':'CPU')+' · '+current.command:'No command running.');
 setText('worker-status',current?.state==='running'?'Local process running':current?'Last run '+current.state:'Idle · no daemon');
 const output=(s.logs||[]).map(l=>l.text).join('\n');if(output!==lastLogs){const t=$('#terminal'),atBottom=t.scrollHeight-t.scrollTop-t.clientHeight<60;t.textContent=output||'Awaiting local operator action.';if(atBottom)t.scrollTop=t.scrollHeight;lastLogs=output;}
 const history=$('#history');if(history){history.replaceChildren();if(!s.history?.length)history.append(el('p','muted','No runs recorded this session.'));
 for(const run of s.history||[]){const r=el('div','history-row'),a=el('div'),b=el('span','tag '+(run.verified?'green-text':'amber-text'),run.state);a.append(el('strong','',run.title),el('small','', ' · '+run.startedAt));r.append(a,b);history.append(r);}}
 const tally=s.current?.kind==='tally'?s.current:s.history?.find(x=>x.kind==='tally');
 setText('tally-status',tally?tally.state:'Ready');setText('tally-result',tally?.verified&&tally?.total===397?String(tally.total):'—');setText('tally-output',tally?.verified?'Local fixture verified. No Preview transaction.':tally?.state==='running'?'Awaiting the real local executable…':'No verified local tally in this session.');
 const attestation=s.current?.kind==='tally'?s.logs?.find(x=>x.text.startsWith('attestation:')):null;
 setText('attestation-text',attestation?.text||'No current local attestation. A worker attestation is not a proof of evaluation.');
 updateButtons();
}
async function poll(){if(statusBusy||document.hidden)return;statusBusy=true;try{
 if(!session)session=(await api('/api/session')).token;
 renderState(await api('/api/status'));
 }catch(e){session=null;state=null;setText('local-state','Console unavailable');$('.status-dot').classList.remove('ready');setText('poll-status','Local API unavailable · no simulated results');updateButtons();}finally{statusBusy=false;}}
function renderNetwork(data){net=data;const ok=data.status==='connected';const label=ok?'RPC connected':'RPC unavailable';setText('network-top','Preview · '+(ok?'read only':'offline'));$('#network-badge .dot').className='dot '+(ok?'green':'amber');
 setText('net-tag',label);$('#net-tag').className='tag '+(ok?'green-text':'amber-text');setText('net-status',label);$('#net-status').className='tag '+(ok?'green-text':'amber-text');
 setText('net-chain',data.chain||'Midnight Preview');setText('best-block',format(data.height));setText('net-best',format(data.height));setText('net-final',format(data.finalizedHeight));setText('chain-caption',ok?'Live public chain · read-only':'No live network reading');setText('network-detail',data.detail||'Official Preview RPC returned chain identity and headers. No transaction submitted.');setText('rpc-latency',format(data.latencyMs)+' ms');setText('rpc-time',data.checkedAt||'—');setText('final-hash','Finalized hash: '+(data.finalizedHash||'—'));
}
async function refreshNetwork(){if(networkBusy||document.hidden)return;networkBusy=true;$('#refresh-network').disabled=true;try{renderNetwork(await api('/api/preview'));}catch(e){renderNetwork({status:'offline',detail:'Local service or Preview RPC unavailable. Retry manually.'});}finally{networkBusy=false;$('#refresh-network').disabled=false;}}
$('#refresh-network').addEventListener('click',refreshNetwork);
async function run(kind,confirmed=false){if(!session)return toast('Local console is not connected.');try{await api('/api/run',{method:'POST',headers:{'Content-Type':'application/json','X-UMBRA-Token':session},body:JSON.stringify({kind,gpu:selectedGpu||null,confirmed})});toast('Started real local command. See execution stream.');await poll();$('#terminal').scrollIntoView({behavior:'smooth',block:'nearest'});}catch(e){toast(e.message);}}
$$('[data-run]').forEach(b=>b.addEventListener('click',()=>{
 const kind=b.dataset.run;if(['gpu-tests','ntt','pbs','probe','gavel-gpu','tfhe-gpu'].includes(kind)){pendingRun=kind;$('#gpu-confirm').checked=false;$('#confirm-run').disabled=true;setText('confirm-copy','This will pin the workload to '+(state.gpus.find(g=>g.uuid===selectedGpu)?.name||selectedGpu)+' and can use significant GPU resources. No other job should be using this device.');$('#confirm-dialog').showModal();}else run(kind);
}));
$('#gpu-confirm').addEventListener('change',e=>$('#confirm-run').disabled=!e.target.checked);$('#confirm-dialog').addEventListener('close',()=>{if($('#confirm-dialog').returnValue==='confirm'&&$('#gpu-confirm').checked&&pendingRun)run(pendingRun,true);pendingRun=null;});
$('#stop-job').addEventListener('click',async()=>{try{await api('/api/stop',{method:'POST',headers:{'Content-Type':'application/json','X-UMBRA-Token':session},body:'{}'});toast('Stop requested.');await poll()}catch(e){toast(e.message)}});
function exportLog(){if(!state)return toast('No local session to export.');const blob=new Blob([JSON.stringify({exportedAt:new Date().toISOString(),repo:state.repo,host:state.host,backend:state.backend,current:state.current,history:state.history,logs:state.logs},null,2)],{type:'application/json'});const u=URL.createObjectURL(blob),a=el('a');a.href=u;a.download='umbra-session-evidence.json';a.click();setTimeout(()=>URL.revokeObjectURL(u),1000);}
$('#export-log')?.addEventListener('click',exportLog);$('#export-log-bottom').addEventListener('click',exportLog);
$$('[data-mode]').forEach(b=>b.addEventListener('click',()=>{$$('[data-mode]').forEach(x=>x.classList.toggle('selected',x===b));const preview=b.dataset.mode==='preview';$('#local-tally').hidden=preview;$('#preview-tally').hidden=!preview;setText('tally-mode',preview?'PREVIEW · WRITE LOCKED':'LOCAL · OFF CHAIN');}));
poll();refreshNetwork();setInterval(poll,2500);setInterval(refreshNetwork,30000);
