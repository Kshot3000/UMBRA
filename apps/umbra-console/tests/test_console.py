import http.client
import json
import os
from pathlib import Path
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import server

class ConsoleTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.root=Path(self.tmp.name)
        for relative in ['Cargo.toml','crates/umbra-node/src/bin/umbra-tally-demo.rs','crates/umbra-cuda/examples/u4r_bench.rs']:
            p=self.root/relative;p.parent.mkdir(parents=True,exist_ok=True);p.write_text('')
        self.c=server.Console(self.root)
        self.c.hardware=lambda:[]
        self.http=server.http.server.ThreadingHTTPServer(('127.0.0.1',0),server.handler_for(self.c))
        self.thread=threading.Thread(target=self.http.serve_forever,daemon=True);self.thread.start()
        self.port=self.http.server_port
    def tearDown(self):
        self.http.shutdown();self.http.server_close();self.thread.join();self.tmp.cleanup()
    def call(self,path,method='GET',data=None,auth=True,origin=None,host=None):
        conn=http.client.HTTPConnection('127.0.0.1',self.port,timeout=10)
        headers={'Host':host or f'127.0.0.1:{self.port}'}
        if method=='POST':
            headers.update({'Content-Type':'application/json','Origin':origin or f'http://127.0.0.1:{self.port}'})
            if auth: headers['X-UMBRA-Token']=self.c.token
        conn.request(method,path,body=json.dumps(data) if data is not None else None,headers=headers)
        r=conn.getresponse();code=r.status;body=r.read();conn.close()
        return code,body
    def test_static_and_status(self):
        for p in ['/','/app.js','/style.css','/assets/eclipse.webp']:
            self.assertEqual(self.call(p)[0],200,p)
        code,body=self.call('/api/status');self.assertEqual(code,200)
        v=json.loads(body);self.assertEqual(v['gpus'],[]);self.assertFalse(v['networkWrites'])
        self.assertEqual(self.call('/../../server.py')[0],404)
        self.assertEqual(self.call('/api/status',host='evil.example')[0],403)
    def test_mutations_gated(self):
        self.assertEqual(self.call('/api/run','POST',{'kind':'tally'},auth=False)[0],403)
        self.assertEqual(self.call('/api/run','POST',{'kind':'tally'},origin='https://evil.example')[0],403)
        self.assertEqual(self.call('/api/run','POST',{'kind':'shell'})[0],400)
        self.assertEqual(self.call('/api/run','POST',{'kind':'ntt','gpu':'GPU-fake','confirmed':True})[0],400)
        self.assertEqual(self.call('/api/submit','POST',{'kind':'preview'})[0],404)
    def test_preview_identity(self):
        def mock_rpc(method,params=None):
            return {'system_chain':'Midnight Preview','chain_getHeader':{'number':'0x10'},'chain_getFinalizedHead':'0xabc'}[method]
        with patch.object(server,'rpc',mock_rpc):
            result=server.preview_status();self.assertEqual(result['status'],'connected');self.assertEqual(result['height'],16);self.assertEqual(result['mode'],'read-only')
        with patch.object(server,'rpc',return_value='Mainnet'):
            self.assertEqual(server.preview_status()['status'],'offline')
    @unittest.skipUnless("tally" in server.COMMANDS,"Tally review not yet present")
    def test_fixture_gate(self):
        if os.name=='nt': self.skipTest('POSIX test fixture; real Windows test by Muse')
        # Tests runner state machine, not actual FHE: fixture subprocess is explicitly synthetic.
        fixture=self.root/'fake-cargo'
        fixture.write_text('#!/bin/sh\nprintf "%s\\n" "tally: 5 contributions -> decrypted total 397 (expected 397)" "demo OK: commit -> compute -> settle verified end to end"\n')
        fixture.chmod(0o700);self.c.cargo=str(fixture)
        self.assertEqual(self.call('/api/run','POST',{'kind':'tally'})[0],202)
        for _ in range(100):
            if self.c.current['state']!='running':break
            time.sleep(.03)
        self.assertEqual(self.c.current['state'],'passed');self.assertEqual(self.c.current['total'],397)
        fixture.write_text('#!/bin/sh\nprintf "%s\\n" "demo OK: commit -> compute -> settle verified end to end"\n')
        self.assertEqual(self.call('/api/run','POST',{'kind':'tally'})[0],202)
        for _ in range(100):
            if self.c.current['state']!='running':break
            time.sleep(.03)
        self.assertEqual(self.c.current['state'],'failed')
    @unittest.skipUnless("pbs" in server.COMMANDS,"Lab review not yet present")
    def test_gpu_preflight_refuses_fallback(self):
        if os.name=='nt': self.skipTest('POSIX fixture')
        fixture=self.root/'fake-cargo'
        fixture.write_text('#!/bin/sh\necho "no device"\nexit 0\n');fixture.chmod(0o700)
        self.c.cargo=str(fixture);gpu='GPU-12345678';self.c.hardware=lambda:[{'uuid':gpu}]
        self.assertEqual(self.call('/api/run','POST',{'kind':'pbs','gpu':gpu,'confirmed':False})[0],400)
        self.assertEqual(self.call('/api/run','POST',{'kind':'pbs','gpu':gpu,'confirmed':True})[0],202)
        for _ in range(100):
            if self.c.current['state']!='running':break
            time.sleep(.03)
        self.assertEqual(self.c.current['state'],'failed')
        self.assertIn('NOT run',' '.join(x['text'] for x in self.c.log))
if __name__=='__main__': unittest.main()
