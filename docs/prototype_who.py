# names the culprit of each stutter from kernel events alone
import re,sys,json,bisect,collections
def load(tag):
    sw=re.compile(r'^\s*(.+)-(\d+)\s+\[(\d+)\] \S+\s+([\d.]+): sched_switch: prev_comm=(.+) prev_pid=(\d+) prev_prio=\d+ prev_state=(\S+) ==> next_comm=(.+) next_pid=(\d+)'); wk=re.compile(r'^\s*(.+)-(\d+)\s+\[(\d+)\] (\S+)\s+([\d.]+): sched_waking: comm=(.+) pid=(\d+)'); bi=re.compile(r'^\s*(.+)-(\d+)\s+\[(\d+)\] \S+\s+([\d.]+): block_bio_queue: \S+ \S+ (\d+) \+ (\d+) \[(.+)\]'); bc=re.compile(r'\[(\d+)\] \S+\s+([\d.]+): block_rq_complete: \S+ \S+ \(\) (\d+) \+')
    E=dict(run=collections.defaultdict(list),off=collections.defaultdict(list),wake=collections.defaultdict(list),io=[],done=[],pair=[]); cur={}; name={}; iss={}
    for l in open(f'ev_{tag}.txt',errors='replace'):
        m=sw.match(l)
        if m:
            c=int(m[3]); t=float(m[4]); p=int(m[6]); n=int(m[9]); name[p]=m[5]; name[n]=m[8]
            if p in cur: E['run'][p].append((cur.pop(p),t,c))
            if n: cur[n]=t
            if p: E['off'][p].append((t,m[7]))
            continue
        m=wk.match(l)
        if m: E['wake'][int(m[7])].append((float(m[5]),int(m[2]),m[4],int(m[3]))); E['pair'].append((float(m[5]),int(m[2]),int(m[7]))) if m[4][2] not in 'hHs' else None; name[int(m[7])]=m[6]; continue
        m=bi.match(l)
        if m: E['io'].append((float(m[4]),int(m[6]),m[7])); continue
        m=bc.search(l)
        if m: E['done'].append(float(m[2]))
    E['name']=name; E['allrun']=sorted((a,b,p) for p,r in E['run'].items() for a,b,_ in r); E['ar0']=[x[0] for x in E['allrun']]; E['io'].sort(); E['io0']=[x[0] for x in E['io']]; E['done'].sort(); E['p0']=[x[0] for x in E['pair']]; return E
def cpu(E,a,b):
    c=collections.Counter(); i=bisect.bisect_left(E['ar0'],a-1)
    while i<len(E['allrun']) and E['ar0'][i]<b:
        s,e,p=E['allrun'][i]; o=min(e,b)-max(s,a)
        if o>0: c[E['name'].get(p,'?')]+=o
        i+=1
    return c
def blame(E,p,a,b,S,depth=0,top=None):
    if depth>4 or b-a<1e-5: return
    N=E['name'].get(p,'?'); runs=[(max(s,a),min(e,b)) for s,e,_ in E['run'][p] if e>a and s<b]; ran=sum(e-s for s,e in runs)
    if depth and ran>0:  # a helper that was busy: who kept it busy?
        i=bisect.bisect_left(E['p0'],a-.3); c=collections.Counter()
        while i<len(E['pair']) and E['p0'][i]<b:
            _,x,y=E['pair'][i]; o=y if x==p else x if y==p else None
            if o and o!=top and o!=p: c[E['name'].get(o,'?')]+=1
            i+=1
        t=sum(c.values())
        for n,k in c.items(): S[n]+=ran*k/t*.95
        S[N]+=ran*(.05 if t else 1)
    pts=[a]+[x for r in runs for x in r]+[b]
    for g0,g1 in zip(pts[::2],pts[1::2]):
        if g1-g0<2e-4: continue
        w=[x for x in E['wake'][p] if g0-1e-3<=x[0]<=g1+1e-6]; k=bisect.bisect_right([t for t,_ in E['off'][p]],g0+1e-6)-1; st=E['off'][p][k][1] if k>=0 else 'S'
        tw=g0 if st.startswith('R') else (w[-1][0] if w else g1)
        if g1-tw>1e-4:  # ready to run, but others had the processor
            c=cpu(E,tw,g1); c.pop(N,None); t=sum(c.values()) or 1
            for n,v in c.items(): S[n]+=(g1-tw)*v/t
        if tw-g0>1e-4:
            if not w: S[N]+=tw-g0; continue
            _,q,fl,_=w[-1]; j=bisect.bisect_left(E['done'],tw-3e-4); io=st.startswith('D') or (fl[2] in 'hHs' and j<len(E['done']) and E['done'][j]<=tw+5e-5 and st[0]!='S')
            if io:
                i=bisect.bisect_left(E['io0'],g0-.3); c=collections.Counter()
                while i<len(E['io']) and E['io0'][i]<tw: _,by,n=E['io'][i]; c[n]+=by; i+=1
                c.pop(E['name'].get(top,''),None); t=sum(c.values()) or 1
                for n,v in c.items(): S[n]+=(tw-g0)*v/t
            elif fl[2] in 'hHs' or q in(0,p): S[N]+=tw-g0   # it chose to sleep
            else: blame(E,q,g0,tw,S,depth+1,top)
def judge(tag,verbose=False):
    E=load(tag); F=json.load(open(f'frames_{tag}.json')); T=json.load(open(f'truth_{tag}.json')); app=[p for p,n in E['name'].items() if n=='app'][0]; R=[]
    for s,e in F:
        if e-s<.1: continue
        h=[x for x in T if s<x['t']+x['d']+.1 and e>x['t']]
        if not h: R.append(('unplanned',0,0)); continue
        S=collections.Counter(); blame(E,app,s,e,S,0,app); S.pop('app',None); c=cpu(E,s,e); c.pop('app',None); a=S.most_common(1)[0][0] if S else '-'; b=c.most_common(1)[0][0] if c else '-'
        R.append((h[0]['kind'],a==h[0]['name'],b==h[0]['name']))
        if verbose: print(h[0]['kind'],h[0]['name'],f'{(e-s)*1000:.0f} ms | ours',a,'| busiest',b)
    return R
if __name__=='__main__':
    A=[]; [A.extend(judge(t,'-v' in sys.argv)) for t in sys.argv[1].split(',')]
    for k in ('cpu','disk','lock','flood','unplanned'):
        x=[r for r in A if r[0]==k]; print(f'{k:10} stutters {len(x):3}  ours right {sum(r[1] for r in x):3}  busiest program right {sum(r[2] for r in x):3}')
    x=[r for r in A if r[0]!='unplanned']; print(f'ALL {len(x)}: ours {100*sum(r[1] for r in x)/max(1,len(x)):.0f}%, busiest program {100*sum(r[2] for r in x)/max(1,len(x)):.0f}%')
