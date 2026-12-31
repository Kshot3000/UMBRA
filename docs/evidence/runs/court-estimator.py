import sys,math,io,contextlib
model,n,sig,sec,logq=sys.argv[1],int(sys.argv[2]),float(sys.argv[3]),sys.argv[4],None
q=998244353
sys.path.insert(0,'/opt/tools/est/'+('quantum' if model=='quantum' else 'lattice-estimator-67e4e7d7f658b572128c22698a0fb6226e1e8358'))
from estimator import *
xs={'t':ND.UniformMod(3),'b':ND.UniformMod(2)}[sec]
p=LWE.Parameters(n=n,q=q,Xs=xs,Xe=ND.DiscreteGaussian(sig))
with contextlib.redirect_stdout(io.StringIO()):
    r=LWE.estimate(p,red_cost_model=RC.BDGL16,quiet=True)
b=sorted((round(float(math.log2(float(v['rop']))),1),k) for k,v in r.items() if float(v['rop'])<float('inf'))
print(model,sec,"n",n,"sigma",sig,b[:3],flush=True)
