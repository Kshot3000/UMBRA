#!/usr/bin/env python3
"""Local-only UMBRA operator console. No wallet, signing, credentials or transactions."""
import argparse
import collections
import csv
import datetime as dt
import http.server
import json
import os
import platform
from pathlib import Path
import re
import secrets
import shutil
import signal
import subprocess
import sys
import threading
import time
import urllib.request
import urllib.error
import webbrowser

HERE = Path(__file__).resolve().parent
WEB = HERE / 'web'
RPC = 'https://rpc.preview.midnight.network'
INDEXER = 'https://indexer.preview.midnight.network/api/v4/graphql'
COMMANDS = {
    'probe': ('CUDA backend probe', ['cargo','run','--release','--locked','-p','umbra-cuda','--features','cuda','--example','console_probe'], 'UMBRA_CUDA_PROBE_OK', True),
    'tally': ('CPU encrypted tally', ['cargo','run','--release','--locked','-p','umbra-node','--bin','umbra-tally-demo'], 'demo OK:', False),
    'cpu-tests': ('CPU workspace verification', ['cargo','test','--locked','--workspace'], 'test result: ok', False),
    'gpu-tests': ('CUDA workspace verification', ['cargo','test','--locked','--workspace','--features','umbra-cuda/cuda'], 'test result: ok', True),
    'ntt': ('Batched NTT benchmark', ['cargo','run','--release','--locked','-p','umbra-cuda','--features','cuda','--example','ntt_batch_bench'], 'correctness gate: batch of 8 distinct products', True),
    'pbs': ('U4R resident PBS benchmark', ['cargo','run','--release','--locked','-p','umbra-cuda','--features','cuda','--example','u4r_bench'], 'U4R_BENCH_DONE', True),
    'gavel-gpu': ('Standalone TFHE-rs auction (8 workers)', ['python','backends/tfhe-rs/bench-silent-gavel.py','gpu','--workers','8','--jobs','96','--gpu','@GPU@'], 'JSON_CORRECTNESS', True),
    'gavel-cpu': ('Standalone TFHE-rs auction (1 worker)', ['python','backends/tfhe-rs/bench-silent-gavel.py','cpu','--workers','1','--jobs','24'], 'JSON_CORRECTNESS', False),
    'tfhe-gpu': ('Standalone TFHE-rs GPU latency', ['cargo','run','--release','--locked','--manifest-path','backends/tfhe-rs/gpu/Cargo.toml','--bin','umbra-eval-tfhe-gpu'], 'JSON_CORRECTNESS', True),
    'tfhe-cpu': ('Standalone TFHE-rs CPU latency', ['cargo','run','--release','--locked','--manifest-path','backends/tfhe-rs/cpu/Cargo.toml','--bin','umbra-eval-tfhe-cpu'], 'JSON_CORRECTNESS', False),
}
def utc():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec='seconds')
def capture(args, cwd=None, timeout=4):
    try:
        p=subprocess.run(args,cwd=cwd,timeout=timeout,capture_output=True,text=True,errors='replace',check=True)
        return p.stdout.strip()
    except (OSError,subprocess.SubprocessError):
        return None
def number(s):
    try: return float(s)
    except (ValueError,TypeError): return None
def gpu_snapshot():
    out=capture(['nvidia-smi','--query-gpu=index,uuid,name,memory.used,memory.total,utilization.gpu,temperature.gpu,power.draw','--format=csv,noheader,nounits'])
    if not out: return []
    devices=[]
    for row in csv.reader(out.splitlines(),skipinitialspace=True):
        if len(row)==8 and re.fullmatch(r'GPU-[a-fA-F0-9-]+',row[1]):
            devices.append(dict(index=row[0],uuid=row[1],name=row[2],used=number(row[3]),total=number(row[4]),util=number(row[5]),temp=number(row[6]),watts=number(row[7])))
    return devices
def rpc(method, params=None):
    data=json.dumps({'jsonrpc':'2.0','id':1,'method':method,'params':params or []}).encode()
    request=urllib.request.Request(RPC,data=data,headers={'Content-Type':'application/json','User-Agent':'UMBRA-Console/0.1'})
    with urllib.request.urlopen(request,timeout=7) as response:
        result=json.loads(response.read(256*1024))
    if 'error' in result or 'result' not in result: raise ValueError('RPC did not return '+method)
    return result['result']
def preview_status():
    start=time.monotonic()
    result={'status':'offline','endpoint':RPC,'indexer':INDEXER,'checkedAt':utc(),'mode':'read-only'}
    try:
        chain=rpc('system_chain')
        if not isinstance(chain,str) or 'preview' not in chain.lower(): raise ValueError('Endpoint did not identify as Preview')
        result.update(status='connected',chain=chain)
        try:
            head=rpc('chain_getHeader')
            finalized=rpc('chain_getFinalizedHead')
            final_header=rpc('chain_getHeader',[finalized])
            result.update(height=int(head['number'],16),finalizedHeight=int(final_header['number'],16),finalizedHash=finalized)
        except (OSError,ValueError,KeyError,TypeError) as e: result['detail']='Chain identity confirmed; block header unavailable.'
    except (OSError,ValueError,KeyError,TypeError) as e:
        result['detail']=str(e)[:180]
    result['latencyMs']=round((time.monotonic()-start)*1000)
    return result

class Console:
    def __init__(self,root):
        self.root=Path(root).resolve()
        self.token=secrets.token_urlsafe(32)
        self.lock=threading.Lock()
        self.current=None
        self.process=None
        self.history=collections.deque(maxlen=20)
        self.log=collections.deque(maxlen=900)
        self.sequence=0
        self.cancelled=False
        self.ready=(self.root/'Cargo.toml').is_file() and (self.root/'crates/umbra-node/src/bin/umbra-tally-demo.rs').is_file() and (self.root/'crates/umbra-cuda/examples/u4r_bench.rs').is_file()
        self.cargo=shutil.which('cargo')
        self.gpus=[]
        self.backend={'label':'Not probed — NVIDIA telemetry is not proof of CUDA execution','state':'unknown'}
        self.host={'name':platform.node(),'platform':('WSL2 / Linux' if 'microsoft' in platform.release().lower() else platform.system()),'driver':(capture(['nvidia-smi','--query-gpu=driver_version','--format=csv,noheader']) or 'Unavailable').splitlines()[0]}
        self.hardware_at=0
        self.hardware_lock=threading.Lock()
        self.commit=capture(['git','rev-parse','--short','HEAD'],self.root) if self.ready else None
        self.dirty=(capture(['git','status','--porcelain','-uno'],self.root) or '') if self.ready else None
    def hardware(self):
        with self.hardware_lock:
            if time.monotonic()-self.hardware_at>3:
                self.gpus=gpu_snapshot()
                self.hardware_at=time.monotonic()
            return list(self.gpus)
    def state(self):
        devices=self.hardware()
        with self.lock:
            return {'repo':{'path':str(self.root),'ready':self.ready,'cargo':bool(self.cargo),'commit':self.commit,'dirty':bool(self.dirty)},'gpus':devices,'host':self.host,'backend':self.backend,
                    'current':dict(self.current) if self.current else None,'history':list(self.history),'logs':list(self.log),
                    'available':list(COMMANDS),'time':utc(),'networkWrites':False}
    def record(self,message):
        with self.lock:
            self.sequence+=1
            self.log.append({'id':self.sequence,'at':utc(),'text':message[:131072]})
            while len(self.log)>1 and sum(len(x['text']) for x in self.log)>2*1024*1024: self.log.popleft()
    def start(self,kind,gpu_uuid=None,confirmed=False):
        if not isinstance(kind,str) or kind not in COMMANDS: raise ValueError('Unknown operation')
        if not (self.ready and self.cargo): raise ValueError('UMBRA checkout and Cargo required. See Setup.')
        title,args,marker,gpu=COMMANDS[kind]
        if os.name=='nt' and kind in {'gavel-gpu','gavel-cpu','tfhe-gpu'}: raise ValueError('This harness requires the WSL2 execution profile.')
        args=[gpu_uuid if x=='@GPU@' else x for x in args]
        if any(not isinstance(x,str) for x in args): raise ValueError('GPU UUID required')
        devices=self.hardware()
        source_commit=capture(['git','rev-parse','--short','HEAD'],self.root)
        tracked=bool(capture(['git','status','--porcelain','-uno'],self.root))
        if gpu and (not isinstance(gpu_uuid,str) or gpu_uuid not in {x['uuid'] for x in devices}): raise ValueError('Select a detected GPU.')
        if gpu and confirmed is not True: raise ValueError('Confirm exclusive GPU use before starting.')
        with self.lock:
            if self.current and self.current['state']=='running': raise ValueError('A job is already running.')
            self.log.clear()
            self.cancelled=False
            self.current={'host':self.host['name'],'environment':self.host['platform'],'sourceCommit':source_commit,'trackedChanges':tracked,'id':secrets.token_hex(6),'kind':kind,'title':title,'state':'running','startedAt':utc(),'gpu':gpu_uuid if gpu else None,'command':' '.join(args),'exitCode':None,'verified':False}
        threading.Thread(target=self.run,args=(args,marker,gpu_uuid if gpu else None),daemon=True).start()
        return dict(self.current)
    def run(self,args,marker,gpu_uuid):
        env=os.environ.copy()
        if gpu_uuid:
            env['CUDA_VISIBLE_DEVICES']=gpu_uuid
            self.record('GPU pinned by UUID: '+gpu_uuid)
        result=-1
        markers=set()
        exact_tally=False
        ntt_gates=set()
        deadline=time.monotonic()+1800
        kind=self.current['kind']
        def invoke(command,expected):
            nonlocal exact_tally
            self.record('$ '+' '.join(command))
            p=None
            try:
                with self.lock:
                    if self.cancelled: raise RuntimeError('Cancelled before launch')
                    kwargs={'start_new_session':True} if os.name!='nt' else {'creationflags':subprocess.CREATE_NEW_PROCESS_GROUP}
                    p=subprocess.Popen([sys.executable if command[0]=='python' else self.cargo,*command[1:]],cwd=self.root,env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,errors='replace',bufsize=1,**kwargs)
                    self.process=p
                def read():
                    nonlocal exact_tally
                    for line in p.stdout:
                        if expected=='JSON_CORRECTNESS':
                            try:
                                report=json.loads(line)
                                if isinstance(report,dict) and report.get('correctness')=='passed': markers.add(expected)
                            except (ValueError,TypeError): pass
                        elif expected in line: markers.add(expected)
                        if '5 contributions -> decrypted total 397 (expected 397)' in line: exact_tally=True
                        if 'correctness gate: batch of 8 distinct products' in line:
                            for n in (1024,4096):
                                if f'N={n}' in line: ntt_gates.add(n)
                        self.record(line.rstrip())
                reader=threading.Thread(target=read,daemon=True); reader.start()
                while p.poll() is None:
                    if time.monotonic()>deadline:
                        self.record('30-minute time limit exceeded. Terminating job.')
                        self.terminate_process(p); break
                    time.sleep(.2)
                code=p.wait(timeout=10); reader.join(timeout=3)
                if p.stdout: p.stdout.close()
                return code
            except Exception as e:
                self.record('Runner error: '+str(e))
                if p and p.poll() is None: self.terminate_process(p)
                return -1
        probe_result=None
        if gpu_uuid and kind!='probe':
            probe=COMMANDS['probe']
            probe_result=invoke(probe[1],probe[2])
            passed=probe_result==0 and probe[2] in markers
            with self.lock:
                self.backend={'state':'passed' if passed else 'failed','label':'CUDA bit-for-bit probe passed' if passed else 'CUDA probe failed — no fallback','gpu':gpu_uuid,'checkedAt':utc()}
            if not passed:
                self.record('CUDA preflight failed; requested GPU operation NOT run.')
        if probe_result is None or (probe_result==0 and COMMANDS['probe'][2] in markers):
            result=invoke(args,marker)
        with self.lock:
            valid=marker in markers and (kind!='tally' or exact_tally) and (kind!='ntt' or ntt_gates=={1024,4096})
            state='cancelled' if self.cancelled else ('passed' if result==0 and valid else 'failed')
            if kind=='probe':
                self.backend={'state':state,'label':('CUDA bit-for-bit probe passed' if state=='passed' else 'CUDA probe did not pass — no fallback'),'gpu':gpu_uuid,'checkedAt':utc()}
            self.current.update(state=state,exitCode=result,verified=state=='passed',finishedAt=utc())
            if kind=='tally' and state=='passed': self.current['total']=397
            self.history.appendleft({**self.current,'logs':list(self.log)})
            self.process=None
        self.record('Process finished: '+state+' (exit '+str(result)+')')
    @staticmethod
    def terminate_process(p):
        if p.poll() is not None: return
        try:
            if os.name=='nt': subprocess.run(['taskkill','/PID',str(p.pid),'/T','/F'],timeout=8,capture_output=True)
            else:
                os.killpg(p.pid,signal.SIGTERM)
                try: p.wait(timeout=3)
                except subprocess.TimeoutExpired: os.killpg(p.pid,signal.SIGKILL)
        except (OSError,subprocess.SubprocessError): pass
    def stop(self):
        with self.lock:
            if not self.current or self.current['state']!='running': raise ValueError('No active job.')
            self.cancelled=True
            p=self.process
        if p: self.terminate_process(p)
        return {'stopping':True}

def handler_for(console):
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self,format,*args): pass
        def permitted(self):
            return self.headers.get('Host','') in {f'127.0.0.1:{self.server.server_port}',f'localhost:{self.server.server_port}'}
        def respond(self,obj,status=200):
            content=json.dumps(obj,ensure_ascii=False).encode()
            self.send_response(status); self.send_header('Content-Type','application/json; charset=utf-8')
            self.send_header('Cache-Control','no-store'); self.send_header('Content-Length',str(len(content)))
            self.send_header('X-Content-Type-Options','nosniff'); self.end_headers(); self.wfile.write(content)
        def do_GET(self):
            if not self.permitted(): return self.respond({'error':'Local host only'},403)
            path=self.path.split('?')[0]
            if path=='/api/session': return self.respond({'token':console.token})
            if path=='/api/status': return self.respond(console.state())
            if path=='/api/preview': return self.respond(preview_status())
            allowed={'/':('index.html','text/html; charset=utf-8'),'/style.css':('style.css','text/css'),'/app.js':('app.js','text/javascript'),'/assets/eclipse.webp':('assets/eclipse.webp','image/webp'),'/assets/processor.webp':('assets/processor.webp','image/webp'),'/assets/umbra-mark.svg':('assets/umbra-mark.svg','image/svg+xml')}
            if path not in allowed: return self.respond({'error':'Not found'},404)
            filename,mime=allowed[path]; data=(WEB/filename).read_bytes()
            self.send_response(200); self.send_header('Content-Type',mime); self.send_header('Content-Length',str(len(data)))
            self.send_header('Cache-Control','no-cache'); self.send_header('X-Content-Type-Options','nosniff')
            self.send_header('Content-Security-Policy',"default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
            self.send_header('Referrer-Policy','no-referrer'); self.end_headers(); self.wfile.write(data)
        def do_POST(self):
            if not self.permitted() or self.headers.get('Origin') not in {f'http://127.0.0.1:{self.server.server_port}',f'http://localhost:{self.server.server_port}'} or not secrets.compare_digest(self.headers.get('X-UMBRA-Token',''),console.token):
                return self.respond({'error':'Local console authorization required'},403)
            if self.headers.get('Content-Type','').split(';')[0]!='application/json': return self.respond({'error':'JSON required'},415)
            try:
                length=int(self.headers.get('Content-Length','0'))
                if not 0<length<=4096: raise ValueError('Invalid request size')
                data=json.loads(self.rfile.read(length))
                if not isinstance(data,dict): raise ValueError('Object required')
                if self.path=='/api/run': return self.respond(console.start(data.get('kind'),data.get('gpu'),data.get('confirmed')),202)
                if self.path=='/api/stop': return self.respond(console.stop(),202)
                if self.path=='/api/shutdown':
                    with console.lock:
                        if console.current and console.current['state']=='running': raise ValueError('Stop active job first')
                    self.respond({'stopping':True},202)
                    threading.Thread(target=self.server.shutdown,daemon=True).start(); return
                return self.respond({'error':'Not found'},404)
            except (ValueError,TypeError) as e: return self.respond({'error':str(e)},400)
    return Handler

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repo',type=Path,default=HERE.parents[1]); parser.add_argument('--port',type=int,default=8765); parser.add_argument('--no-browser',action='store_true')
    args=parser.parse_args(); console=Console(args.repo)
    with http.server.ThreadingHTTPServer(('127.0.0.1',args.port),handler_for(console)) as server:
        url=f'http://127.0.0.1:{server.server_port}/'; print('UMBRA Console:',url,flush=True); print('Repo:',console.root,flush=True)
        if not args.no_browser: threading.Timer(.5,lambda:webbrowser.open(url)).start()
        try: server.serve_forever()
        except KeyboardInterrupt:
            if console.process: console.terminate_process(console.process)
if __name__=='__main__': main()
