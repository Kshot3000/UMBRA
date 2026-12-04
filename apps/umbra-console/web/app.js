'use strict';

const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const titles = {overview:'Command center',tally:'Tally demo',compute:'Compute laboratory',network:'Midnight Preview',jobs:'Job board',evidence:'Evidence vault',posture:'Security posture',setup:'Setup & safety'};
const gpuKinds = new Set(['gpu-tests','ntt','pbs','probe','gavel-gpu','tfhe-gpu']);
let session=null, state=null, localFresh=false, selectedGpu='', activeView='overview';
let pendingRun=null, toastTimer=null, networkBusy=false, statusPromise=null, requestBusy=false;
let deviceOptionsKey='', deviceRowsKey='', historyKey='', logLines=[], logKey=null;
const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)');
let manualPause=false;

function setText(id,text){
  const e=document.getElementById(id);
  if(e&&e.textContent!==String(text))e.textContent=text;
}
function el(tag,cls,text){
  const n=document.createElement(tag);
  if(cls)n.className=cls;
  if(text!==undefined)n.textContent=text;
  return n;
}
function toast(message){
  const e=$('#toast');e.textContent=message;e.classList.add('show');
  clearTimeout(toastTimer);toastTimer=setTimeout(()=>e.classList.remove('show'),4500);
}
function showView(view,{push=false,focus=false}={}){
  if(!Object.prototype.hasOwnProperty.call(titles,view)||!document.getElementById(view))view='overview';
  activeView=view;
  $$('.view').forEach(section=>section.classList.toggle('active',section.id===view));
  $$('.nav').forEach(button=>{
    const current=button.dataset.view===view;
    button.classList.toggle('active',current);
    if(current)button.setAttribute('aria-current','page');else button.removeAttribute('aria-current');
  });
  setText('heading',titles[view]);
  if(location.hash!=='#'+view)history[push?'pushState':'replaceState'](null,'','#'+view);
  window.scrollTo({top:0,behavior:'instant'});
  // Keep the selected tab visible in the narrow horizontal navigation rail.
  const nav=$('.side nav'), selected=$('.nav.active');
  if(nav&&selected&&nav.scrollWidth>nav.clientWidth){
    const offset=selected.offsetLeft-nav.offsetLeft;
    if(offset<nav.scrollLeft||offset+selected.offsetWidth>nav.scrollLeft+nav.clientWidth)nav.scrollLeft=offset-8;
  }
  if(focus)$('#heading').focus({preventScroll:true});
}
$$('[data-view]').forEach(b=>b.addEventListener('click',()=>showView(b.dataset.view,{push:true,focus:true})));
$$('a[href^="#"]').forEach(a=>a.addEventListener('click',event=>{
  const view=a.getAttribute('href').slice(1);
  if(a.id==='skip-main'){event.preventDefault();$('#main-content').focus();return;}
  if(Object.prototype.hasOwnProperty.call(titles,view)){event.preventDefault();showView(view,{push:true,focus:true});}
}));
window.addEventListener('hashchange',()=>showView(location.hash.slice(1)));
window.addEventListener('popstate',()=>showView(location.hash.slice(1)));
showView(location.hash.slice(1)||'overview');
// Initial fragment navigation can run after the deferred script. Preserve
// the title/status bar at the top on the initial route as well.
window.addEventListener('load',()=>window.scrollTo({top:0,behavior:'instant'}),{once:true});
$('#network-badge').addEventListener('click',()=>showView('network',{push:true,focus:true}));

function motionState(){
  const paused=manualPause||reduceMotion.matches;
  document.body.classList.toggle('motion-paused',paused);
  $('#motion').setAttribute('aria-pressed',String(paused));
  const label=reduceMotion.matches?'Motion disabled by system preference':paused?'Resume animation':'Pause animation';
  $('#motion').setAttribute('aria-label',label);$('#motion').title=label;
  $('#motion').dataset.paused=String(paused);
}
$('#motion').addEventListener('click',()=>{
  if(reduceMotion.matches){toast('Motion is disabled by your system accessibility preference.');return;}
  manualPause=!manualPause;motionState();
});
reduceMotion.addEventListener('change',motionState);motionState();
function jumpOutput(){
  $('#execution-stream').scrollIntoView({behavior:manualPause||reduceMotion.matches?'instant':'smooth',block:'start'});
  $('#terminal').focus({preventScroll:true});
}
$('#jump-output').addEventListener('click',jumpOutput);

async function api(path,options={}){
  const controller=new AbortController();
  const timeout=setTimeout(()=>controller.abort(),path==='/api/preview'?34000:12000);
  try{
    const res=await fetch(path,{...options,signal:controller.signal,cache:'no-store'});
    const value=await res.json();
    if(!res.ok)throw new Error(value.error||'Request failed');
    return value;
  }finally{clearTimeout(timeout);}
}
const numeric=v=>typeof v==='number'&&Number.isFinite(v);
function format(v,digits=0,unit=''){return numeric(v)?v.toLocaleString('en-US',{maximumFractionDigits:digits})+unit:'—';}
function stamp(value){const date=new Date(value);return value&&Number.isFinite(date.getTime())?date.toLocaleTimeString():'time unavailable';}
function meter(label,value,labelValue,cls=''){
  const wrap=el('div','gpu-meter'), info=el('div','gpu-meter-label');
  info.append(el('span','',label),el('strong','',labelValue));
  const available=numeric(value)&&value>=0&&value<=100;
  const track=el('div','meter '+cls+(available?'':' unavailable'));
  if(available){
    track.setAttribute('role','meter');track.setAttribute('aria-label',label);
    track.setAttribute('aria-valuemin','0');track.setAttribute('aria-valuemax','100');
    track.setAttribute('aria-valuenow',String(Math.round(value)));
    const bar=el('span');bar.style.width=value+'%';track.append(bar);
  }else{track.setAttribute('aria-hidden','true');}
  wrap.append(info,track);return wrap;
}
function renderGpu(devices){
  const list=$('#gpu-list'), rowsKey=JSON.stringify(devices);
  if(rowsKey!==deviceRowsKey){
    list.replaceChildren();
    if(!devices.length)list.append(el('p','muted','No NVIDIA telemetry available on this execution host. CUDA is not assumed. CPU path is explicit.'));
    for(const g of devices){
      const card=el('div','gpu-row'),head=el('div','gpu-row-top'),meters=el('div','gpu-meters'),metrics=el('div','gpu-metrics');
      head.append(el('strong','',g.name),el('small','','GPU '+g.index));
      const memoryKnown=numeric(g.total)&&g.total>0&&numeric(g.used)&&g.used>=0&&g.used<=g.total;
      const utilKnown=numeric(g.util)&&g.util>=0&&g.util<=100;
      meters.append(
        meter('VRAM',memoryKnown?g.used/g.total*100:null,memoryKnown?format(g.used)+' / '+format(g.total)+' MiB':'Unavailable'),
        meter('Utilization',utilKnown?g.util:null,utilKnown?format(g.util)+'%':'Unavailable','util-meter')
      );
      metrics.append(el('span','','Temperature '+format(g.temp,0,' °C')),el('span','','Power '+format(g.watts,1,' W')));
      card.append(head,meters,metrics);list.append(card);
    }
    deviceRowsKey=rowsKey;
  }
  setText('gpu-count',devices.length+' detected');
  setText('device-state',devices.length+' NVIDIA devices');
  // Keep the select/keyboard focus untouched while only telemetry changes.
  const select=$('#gpu-select'), optionsKey=JSON.stringify(devices.map(g=>[g.uuid,g.index,g.name]));
  if(optionsKey!==deviceOptionsKey){
    select.replaceChildren(el('option','',devices.length?'Select detected GPU':'No detected GPU'));
    select.firstChild.value='';
    for(const g of devices){const opt=el('option','','GPU '+g.index+' · '+g.name);opt.value=g.uuid;select.append(opt);}
    selectedGpu=devices.some(g=>g.uuid===selectedGpu)?selectedGpu:'';
    select.value=selectedGpu;deviceOptionsKey=optionsKey;
  }
}
$('#gpu-select').addEventListener('change',e=>{selectedGpu=e.target.value;updateButtons();});
function updateButtons(){
  const ready=Boolean(localFresh&&session&&state?.repo?.ready&&state?.repo?.cargo);
  const busy=requestBusy||state?.current?.state==='running';
  const available=state?.available;
  $$('[data-run]').forEach(b=>{
    const kind=b.dataset.run,gpu=gpuKinds.has(kind),supported=!Array.isArray(available)||available.includes(kind);
    b.disabled=!ready||busy||!supported||(gpu&&!selectedGpu);
    b.title=!localFresh?'Wait for fresh local status':!ready?'Check Setup: local repo and Cargo required':!supported?'Not available in this console version':busy?'A job or request is running':gpu&&!selectedGpu?'Select GPU in Command center':'';
  });
  $('#gpu-select').disabled=!localFresh||requestBusy||state?.current?.state==='running';
  $('#stop-job').disabled=!localFresh||!session||requestBusy||state?.current?.state!=='running';
  $('#export-log-bottom').disabled=!state;
  if($('#export-log'))$('#export-log').disabled=!state;
}
function updateOperation(){
  const current=state?.current;
  let tone='waiting',label='Waiting for local service',detail='No command has been started by this console.';
  if(!localFresh&&state){
    tone='stale';label='Cached status · local service not confirmed';
    detail='Last observed '+stamp(state.time)+' · no current execution claim';
  }else if(localFresh){
    if(requestBusy){tone='running';label='Local request pending';detail='Waiting for the service to acknowledge the request.';}
    else if(current){
      tone=['running','passed','failed'].includes(current.state)?current.state:'idle';
      label=(current.title||'Local command')+' · '+current.state;
      detail=(current.gpu?'CUDA requested (pinned)':'CPU')+' · '+(current.host||'host unknown')+' · '+(current.environment||'environment unknown');
    }else{tone='idle';label='Local worker idle';detail='No daemon running · choose a local operation.';}
  }else if(document.body.dataset.localState==='stale'){
    tone='stale';label='Local service unavailable';detail='No verified snapshot available. Execution disabled.';
  }
  $('#operation-bar').dataset.tone=tone;setText('operation-label',label);setText('operation-meta',detail);
}
function setFreshness(fresh,reason=''){
  const recovered=fresh&&!localFresh;
  localFresh=fresh;
  const hasSnapshot=Boolean(state);
  document.body.dataset.localState=fresh?'fresh':'stale';
  $('#service-chip').dataset.tone=fresh?'fresh':'stale';
  setText('service-label',fresh?'Local · online':hasSnapshot?'Local · cached':'Local · offline');
  setText('local-state',fresh?'Console online':hasSnapshot?'Cached snapshot':'Console unavailable');
  $('.status-dot').classList.toggle('ready',fresh);
  $('#snapshot-dot').className='dot '+(fresh?'green':'amber');
  setText('snapshot-state',fresh?'Live snapshot · '+stamp(state.time):hasSnapshot?'Cached snapshot · '+stamp(state.time)+' · '+reason:'No local snapshot · '+reason);
  $('#setup-cache').hidden=fresh||!hasSnapshot;
  if(!fresh){
    renderNetwork({status:'unknown',detail:'Local status is unconfirmed; refresh Preview after reconnecting.'});
    setText('worker-status',hasSnapshot?'Cached · current state unknown':'Unavailable');
    setText('gpu-count',hasSnapshot?'Cached '+(state.gpus||[]).length+' detected':'Unavailable');
    setText('job-status',hasSnapshot?'Cached':'Unavailable');
    $('#job-status').className='tag amber-text';
    setText('poll-status',hasSnapshot?'Cached output · '+stamp(state.time):'Local API unavailable · no simulated results');
    setText('last-updated',hasSnapshot?'Last observed '+stamp(state.time):'Local API unavailable');
    if(hasSnapshot){
      setText('tally-status','Cached · not current');
      setText('tally-output','Last local snapshot only. No current execution or Preview transaction is claimed.');
    }
  }
  updateOperation();updateButtons();
  if(recovered&&!document.hidden)refreshNetwork();
}
function renderLogs(){
  const filter=$('#log-filter').value.trim().toLocaleLowerCase();
  const shown=filter?logLines.filter(line=>line.toLocaleLowerCase().includes(filter)):logLines;
  const t=$('#terminal'), value=shown.join('\n')|| (filter?'No matching output lines.':'Awaiting local operator action.');
  if(t.textContent!==value){t.textContent=value;if($('#log-follow').checked)t.scrollTop=t.scrollHeight;}
  setText('log-count',filter?shown.length+' of '+logLines.length+' lines':logLines.length+' lines');
}
$('#log-filter').addEventListener('input',renderLogs);
$('#log-follow').addEventListener('change',()=>{if($('#log-follow').checked)$('#terminal').scrollTop=$('#terminal').scrollHeight;});
$('#terminal').addEventListener('scroll',()=>{const t=$('#terminal');if(t.scrollHeight-t.scrollTop-t.clientHeight>60)$('#log-follow').checked=false;});

function renderState(s){
  state=s;renderGpu(s.gpus||[]);
  setText('repo-path',s.repo.path);setText('repo-commit',(s.repo.commit||'Unavailable')+(s.repo.dirty?' · tracked changes':''));
  setText('cargo-state',s.repo.cargo?'Cargo found':'Cargo not detected');setText('poll-status','Local snapshot · '+stamp(s.time));setText('last-updated','Updated '+stamp(s.time));
  setText('machine-host',s.host?.name||'Unknown');setText('host-platform',s.host?.platform||'Unknown');setText('driver-version',s.host?.driver||'Unavailable');
  setText('backend-probe',(s.backend?.label||'Not probed')+(s.backend?.gpu?' · '+s.backend.gpu.slice(0,12)+'…':''));
  setText('parameter-label','v1 · N=1024 · teaching parameters only');
  const current=s.current;
  setText('job-status',current?current.state:'Idle');
  $('#job-status').className='tag '+(current?.state==='passed'?'green-text':current?.state==='failed'?'amber-text':'');
  setText('job-info',current?current.title+' · '+(current.host||'host unknown')+' / '+(current.environment||'environment unknown')+' · '+(current.gpu?'CUDA requested (pinned)':'CPU')+' · '+current.command:'No command running.');
  setText('worker-status',current?.state==='running'?'Local process running':current?'Last run '+current.state:'Idle · no daemon');
  const logs=(s.logs||[]).map(line=>line.text), nextLogKey=JSON.stringify(logs);
  if(nextLogKey!==logKey){logLines=logs;logKey=nextLogKey;renderLogs();}
  const history=$('#history'), nextHistoryKey=JSON.stringify(s.history||[]);
  if(history&&nextHistoryKey!==historyKey){
    history.replaceChildren();if(!s.history?.length)history.append(el('p','muted','No runs recorded this session.'));
    for(const run of s.history||[]){const r=el('div','history-row'),a=el('div'),b=el('span','tag '+(run.verified?'green-text':'amber-text'),run.state);a.append(el('strong','',run.title),el('small','',' · '+run.startedAt));r.append(a,b);history.append(r);}
    historyKey=nextHistoryKey;
  }
  const tally=s.current?.kind==='tally'?s.current:s.history?.find(x=>x.kind==='tally');
  setText('tally-status',tally?tally.state:'Ready');
  const verified=tally?.verified&&tally?.total===397;
  setText('tally-result',verified?String(tally.total):'—');
  setText('tally-output',verified?'Local fixture verified. No Preview transaction.':tally?.state==='running'?'Awaiting the real local executable…':'No verified local tally in this session.');
  const attestation=s.current?.kind==='tally'?s.logs?.find(x=>x.text.startsWith('attestation:')):null;
  setText('attestation-text',attestation?.text||'No current local attestation. A worker attestation is not a proof of evaluation.');
  setFreshness(true);
  if(document.hidden)setFreshness(false,'window hidden');
}
function poll(){
  if(document.hidden)return Promise.resolve();
  if(statusPromise)return statusPromise;
  statusPromise=(async()=>{
    try{
      if(!session)session=(await api('/api/session')).token;
      renderState(await api('/api/status'));
    }catch(e){session=null;setFreshness(false,'connection unavailable');}
  })().finally(()=>{statusPromise=null;});
  return statusPromise;
}
function renderNetwork(data){
  const ok=data.status==='connected';
  const unknown=data.status==='unknown';
  const label=ok?'RPC connected':unknown?'RPC unconfirmed':'RPC unavailable';
  setText('network-top','Preview · '+(ok?'read only':unknown?'unconfirmed':'offline'));
  $('#network-badge .dot').className='dot '+(ok?'green':'amber');
  setText('net-tag',label);$('#net-tag').className='tag '+(ok?'green-text':'amber-text');
  setText('net-status',label);$('#net-status').className='tag '+(ok?'green-text':'amber-text');
  setText('net-chain',ok?(data.chain||'Midnight Preview'):'Midnight Preview');
  setText('best-block',format(ok?data.height:null));setText('net-best',format(ok?data.height:null));
  setText('net-final',format(ok?data.finalizedHeight:null));
  setText('chain-caption',ok?'Live public chain · read-only':'No live network reading');
  setText('network-detail',data.detail||(ok?'Official Preview RPC returned chain identity and headers. No transaction submitted.':'No confirmed Preview chain response.'));
  setText('rpc-latency',format(ok?data.latencyMs:null,0,' ms'));setText('rpc-time',data.checkedAt||'—');
  setText('final-hash','Finalized hash: '+(ok&&data.finalizedHash?data.finalizedHash:'—'));
}
async function refreshNetwork(){
  if(networkBusy||document.hidden)return;networkBusy=true;$('#refresh-network').disabled=true;
  try{const data=await api('/api/preview');renderNetwork(document.hidden?{status:'unknown',detail:'Window hidden; refresh Preview when visible.'}:data);}catch(e){renderNetwork({status:'offline',detail:'Local service or Preview RPC unavailable. Retry manually.'});}
  finally{networkBusy=false;$('#refresh-network').disabled=false;}
}
$('#refresh-network').addEventListener('click',refreshNetwork);
async function refreshAfterRequest(){if(statusPromise)await statusPromise;await poll();}
async function run(kind,confirmed=false,gpu=null){
  if(!localFresh||!session||!state?.repo?.ready||!state?.repo?.cargo||requestBusy||state?.current?.state==='running')return toast('Local command unavailable. Wait for a fresh idle snapshot.');
  if(gpuKinds.has(kind)&&(!confirmed||!gpu||gpu!==selectedGpu||!state.gpus?.some(g=>g.uuid===gpu)))return toast('GPU selection changed or is unavailable. Confirm again.');
  requestBusy=true;updateButtons();updateOperation();
  try{
    await api('/api/run',{method:'POST',headers:{'Content-Type':'application/json','X-UMBRA-Token':session},body:JSON.stringify({kind,gpu:gpuKinds.has(kind)?gpu:null,confirmed})});
    toast('Started real local command. See execution stream.');await refreshAfterRequest();jumpOutput();
  }catch(e){toast(e.message);await refreshAfterRequest();}
  finally{requestBusy=false;updateButtons();updateOperation();}
}
$$('[data-run]').forEach(b=>b.addEventListener('click',()=>{
  if(b.disabled)return;
  const kind=b.dataset.run;
  if(gpuKinds.has(kind)){
    pendingRun={kind,gpu:selectedGpu};
    $('#gpu-confirm').checked=false;$('#confirm-run').disabled=true;
    const device=state?.gpus?.find(g=>g.uuid===selectedGpu);
    setText('confirm-copy','This will pin the workload to '+(device?.name||selectedGpu)+' ('+selectedGpu+') and can use significant GPU resources. No other job should be using this device.');
    $('#confirm-dialog').returnValue='';$('#confirm-dialog').showModal();
  }else run(kind);
}));
$('#gpu-confirm').addEventListener('change',e=>$('#confirm-run').disabled=!e.target.checked);
$('#confirm-dialog').addEventListener('close',()=>{
  const request=pendingRun;pendingRun=null;
  if($('#confirm-dialog').returnValue==='confirm'&&$('#gpu-confirm').checked&&request)run(request.kind,true,request.gpu);
});
$('#stop-job').addEventListener('click',async()=>{
  if($('#stop-job').disabled)return;
  requestBusy=true;updateButtons();updateOperation();
  try{await api('/api/stop',{method:'POST',headers:{'Content-Type':'application/json','X-UMBRA-Token':session},body:'{}'});toast('Stop requested.');await refreshAfterRequest();}
  catch(e){toast(e.message);await refreshAfterRequest();}
  finally{requestBusy=false;updateButtons();updateOperation();}
});
function exportLog(){
  if(!state)return toast('No local session to export.');
  const blob=new Blob([JSON.stringify({exportedAt:new Date().toISOString(),snapshotFresh:localFresh,snapshotTime:state.time,repo:state.repo,host:state.host,backend:state.backend,current:state.current,history:state.history,logs:state.logs},null,2)],{type:'application/json'});
  const u=URL.createObjectURL(blob),a=el('a');a.href=u;a.download=localFresh?'umbra-session-evidence.json':'umbra-cached-session-evidence.json';a.click();setTimeout(()=>URL.revokeObjectURL(u),1000);
  if(!localFresh)toast('Exported cached snapshot, explicitly labelled as stale.');
}
$('#export-log')?.addEventListener('click',exportLog);$('#export-log-bottom').addEventListener('click',exportLog);
$$('[data-mode]').forEach(b=>b.addEventListener('click',()=>{
  $$('[data-mode]').forEach(x=>{x.classList.toggle('selected',x===b);x.setAttribute('aria-pressed',String(x===b));});
  const preview=b.dataset.mode==='preview';$('#local-tally').hidden=preview;$('#preview-tally').hidden=!preview;
  setText('tally-mode',preview?'PREVIEW · WRITE LOCKED':'LOCAL · OFF CHAIN');
}));
document.addEventListener('visibilitychange',()=>{
  document.body.classList.toggle('hidden',document.hidden);
  if(document.hidden){if(state)setFreshness(false,'window hidden');}
  else{poll();refreshNetwork();}
});
updateButtons();poll();refreshNetwork();
setInterval(poll,2500);setInterval(refreshNetwork,30000);
