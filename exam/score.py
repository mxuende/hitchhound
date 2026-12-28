"""Marks an answerer against recordings whose truth is known.
  python3 score.py ANSWERER DIR...      each DIR holds rec.txt (or rec.txt.gz), stalls.json, procs.json, truth.json
ANSWERER is a program called as `ANSWERER explain rec.txt stalls.json procs.json` that prints one JSON line per stall,
or one of the built-in ones: busiest (most processor time during the stall), prototype (docs/prototype_who.py),
random (some program that ran), first (always the same program), oracle (knows the truth, must get 100%).
Options: --json FILE save everything, --cases list every stall that was not right.

How a stall is marked. Sure = "Likely" or "Certain"; anything else, or culprit "unknown", is "not sure".
  right      named one of the accepted answers, or was not sure where the truth says nobody could be
  not sure   named nobody although it could have been known
  innocent   named a program that did not do it. Calling the frozen program guilty when it was not counts here too
  wrong      a name that is true but could only be guessed, or any other wrong answer (memory, slow disk, system, network ... that was not it)
Several stalls of one incident are not independent: at most four of them are marked (drawn by lot),
and the per-incident numbers count each incident once
(one false answer spoils the whole incident; doubt about some of its stalls does not make a right name wrong), and the pass lines are shown for both."""
import sys,os,re,json,gzip,math,bisect,random,subprocess,tempfile,collections,importlib.util,time
HERE=os.path.dirname(os.path.abspath(__file__)); BAD=['right','notsure','wrong','innocent']
def wilson(k,n,z=1.96):
    if not n: return 0,0,1
    p=k/n; d=1+z*z/n; c=(p+z*z/2/n)/d; h=z*math.sqrt(p*(1-p)/n+z*z/4/n/n)/d; return p,max(0,c-h),min(1,c+h)
def pct(k,n): p,a,b=wilson(k,n); return f'{100*p:5.1f}% [{100*a:.0f}-{100*b:.0f}]' if n else '    -        '
def mark(a,t):
    k,n=a.get('culprit','unknown'),a.get('name') or ''; acc=[tuple(x) for x in t['accept']]
    if k=='addon': n=re.split(r'[\\/]',n)[-1] # the file's name is enough
    if a.get('sure') not in('Likely','Certain') or k=='unknown': return 'right' if t.get('unsure_ok') else 'notsure'
    if k in('program','memory','addon') and (k,n) in acc or k not in('program','memory','addon') and any(k==x[0] for x in acc): return 'right'
    if [k,n] in t.get('real',[]): return 'wrong' # true, but nothing in the recording shows it: a lucky guess
    return 'innocent' if k in('program','itself','addon') or k=='memory' and n else 'wrong'
def worst(m):
    "one mark for a whole incident: a single false accusation spoils it; otherwise the commoner of right and not sure"
    return 'innocent' if 'innocent' in m else 'wrong' if 'wrong' in m else 'right' if m.count('right')>m.count('notsure') else 'notsure'
def guess_right(a,t): return mark(dict(a,sure='Certain'),t)=='right'
# ---------- the built-in answerers read the text themselves
HD=re.compile(r'^\s*(.+?)-(\d+)\s+(?:\(\s*([\d-]+)\)\s+)?\[(\d+)\] (\S+)\s+([\d.]+): (\w+): (.*)$')
SW=re.compile(r'prev_comm=(.*) prev_pid=(\d+) prev_prio=-?\d+ prev_state=(\S+) ==> next_comm=(.*) next_pid=(\d+)'); WK=re.compile(r'comm=(.*) pid=(\d+)'); BI=re.compile(r'\S+ \S+ (\d+) \+ (\d+) \[(.*)\]')
def events(d):
    D=collections.defaultdict; E=dict(run=D(list),off=D(list),wake=D(list),io=[],done=[],pair=[]); cur={}; name={}; tg={}; pr=json.load(open(d+'/procs.json')); com={}
    def nm(t): return pr[str(t)]['name'] if str(t) in pr else com.get(tg.get(t,t),com.get(t,'?'))
    ios=[]
    with (gzip.open(d+'/rec.txt.gz','rt',errors='replace') if not os.path.exists(d+'/rec.txt') else open(d+'/rec.txt',errors='replace')) as f:
        for l in f:
            if ': sched_' not in l and ': block_' not in l: continue
            m=HD.match(l)
            if not m: continue
            who,g,c,fl,t,ev,b=int(m[2]),m[3],int(m[4]),m[5],float(m[6]),m[7],m[8]
            if g and g[0].isdigit(): tg[who]=int(g)
            if ev=='sched_switch':
                x=SW.match(b); p,n=int(x[2]),int(x[5]); com[p]=x[1]; com[n]=x[4]
                if p in cur: E['run'][p].append((cur.pop(p),t,c))
                if n: cur[n]=t
                if p: E['off'][p].append((t,x[3]))
            elif ev=='sched_waking': x=WK.match(b); q=int(x[2]); com[q]=x[1]; E['wake'][q].append((t,who,fl,c)); E['pair'].append((t,who,q)) if fl[2:3] not in tuple('hHs') else None
            elif ev=='block_bio_queue': x=BI.search(b); x and ios.append((t,int(x[2]),who))
            elif ev=='block_rq_complete': E['done'].append(t)
    for t in set(com)|set(E['run']): name[t]=nm(t)
    E['io']=sorted((t,k,name.get(w,'?')) for t,k,w in ios); E['name']=name; E['allrun']=sorted((a,b,p) for p,r in E['run'].items() for a,b,_ in r); E['ar0']=[x[0] for x in E['allrun']]; E['io0']=[x[0] for x in E['io']]; E['done'].sort(); E['p0']=[x[0] for x in E['pair']]; E['pid']={t:pr[str(t)]['pid'] if str(t) in pr else tg.get(t,t) for t in name}; return E
def load_proto():
    s=importlib.util.spec_from_file_location('proto',HERE+'/../docs/prototype_who.py'); m=importlib.util.module_from_spec(s); s.loader.exec_module(m); return m
KERN=re.compile(r'^(kworker|ksoftirqd|swapper|migration|jbd2|rcu|<idle>|kswapd|loop\d|\?)')
def builtin(which,d,st,tr):
    if which=='oracle': return [dict(culprit=(t['accept'] or [('unknown','')])[0][0],name=(t['accept'] or [('unknown','')])[0][1],sure='Certain') for t in tr]
    E=events(d); P=load_proto(); out=[]; rnd=random.Random(1)
    for s in st:
        v=s['tid']; c=P.cpu(E,s['from'],s['to']); me=E['name'].get(v,'?'); c={k:x for k,x in c.items() if k!=me and not KERN.match(k)}
        if which=='busiest': a=max(c,key=c.get) if c else ''
        elif which=='random': a=rnd.choice(sorted(c)) if c else ''
        elif which=='first': a=sorted(set(E['name'].values()))[len(E['name'])//3]
        else:
            S=collections.Counter(); P.blame(E,v,s['from'],s['to'],S,0,v); own=S.pop(me,0); S.pop('?',None); a=S.most_common(1)[0][0] if S else ''
            if own>sum(S.values())*2: out.append(dict(culprit='itself',name='',sure='Likely')); continue
        out.append(dict(culprit='program' if a else 'unknown',name=a,sure='Likely' if a else 'Unsure'))
    return out
def answers(who,d,st,tr):
    if who in('busiest','prototype','random','first','oracle'): return builtin(who,d,st,tr),0
    rec=d+'/rec.txt'; tmp=None
    if not os.path.exists(rec): tmp=tempfile.NamedTemporaryFile(suffix='.txt',dir=os.environ.get('TMPDIR','/tmp')); subprocess.check_call(['zcat',rec+'.gz'],stdout=tmp); rec=tmp.name
    t=time.time(); r=subprocess.run([who,'explain',rec,d+'/stalls.json',d+'/procs.json'],capture_output=True,text=True); t=time.time()-t
    a=[json.loads(l) for l in r.stdout.splitlines() if l.startswith('{')]
    if r.returncode or len(a)!=len(st): print(f'!! {d}: exit {r.returncode}, {len(a)} answers for {len(st)} stalls. {r.stderr[-300:]}'); a=(a+[dict(culprit='unknown',sure='Unsure')]*len(st))[:len(st)]
    return a,t
def table(rows,title):
    print(f'\n{title}\n{"cause":14}{"n":>5} {"right":>18} {"innocent accused":>18} {"other wrong":>18} {"not sure":>18}'); by=collections.defaultdict(list)
    for c,m in rows: by[c].append(m)
    for c in sorted(by)+['TOTAL']: x=by[c] if c!='TOTAL' else [m for _,m in rows]; print(f'{c:14}{len(x):5} '+' '.join(f'{pct(x.count(k),len(x)):>18}' for k in('right','innocent','wrong','notsure')))
def line(tag,k,n,lim,up):
    "k of n against a limit; the last column is what the numbers can really promise: the far end of the 95% interval"
    p,a,b=wilson(k,n); ok=(p>=lim if up else p<=lim) if n else None; far=a if up else b; print(f'  {tag:60} {k:4} of {n:<4} {pct(k,n)}  need {"at least" if up else "at most"} {100*lim:g}%  '+('NO CASES' if ok is None else ('PASS' if ok else 'FAIL')+f', true rate could still be {"as low as" if up else "as high as"} {100*far:.1f}%')); return ok
def main():
    a=[x for x in sys.argv[1:] if not x.startswith('--')]; js=None
    if '--json' in sys.argv: js=sys.argv[sys.argv.index('--json')+1]; a.remove(js)
    who,dirs=a[0],a[1:]; R=[]; skipped=0; slow=0
    for d in dirs:
        d=d.rstrip('/'); st=json.load(open(d+'/stalls.json')); T=json.load(open(d+'/truth.json')); tr=T['stalls']; an,t=answers(who,d,st,tr); slow=max(slow,t); by=collections.defaultdict(list); [by[x.get('inc')].append(i) for i,x in enumerate(tr) if x['accept']]
        drop={i for k,v in by.items() if len(v)>4 for i in set(v)-set(random.Random(k).sample(v,4))} # long incidents must not outvote the others
        for i,(x,s,y) in enumerate(zip(tr,st,an)):
            if not x['accept']: skipped+=1; continue
            if i in drop: continue
            R.append(dict(dir=d,i=i,cause=x['cause'],kind=x.get('kind',''),inc=x['inc'],ms=1000*(s['to']-s['from']),mark=mark(y,x),sure=y.get('sure'),named=y.get('sure') in('Likely','Certain') and y.get('culprit')!='unknown',guess=guess_right(y,x),ans=[y.get('culprit'),y.get('name','')],how=y.get('how'),accept=x['accept'],unsure_ok=x.get('unsure_ok',False),took=t))
    print(f'answerer: {who}\nrecordings {len(dirs)}, stalls marked {len(R)}, incidents {len({r["inc"] for r in R})}, stalls without a planted cause (not counted) {skipped}'+(f', slowest recording took {slow:.1f} s' if slow else ''))
    if not R: return
    I=collections.defaultdict(list); [I[r['inc']].append(r) for r in R]
    inc=[(x[0]['cause'],worst([r['mark'] for r in x]),x) for x in I.values()]
    table([(r['cause'],r['mark']) for r in R],'PER STALL (95% intervals in brackets)'); table([(c,m) for c,m,_ in inc],'PER INCIDENT, each counted once')
    x=[r for r in R if r['mark']=='innocent']; print(f"\nof the {len(x)} stalls with an innocent accused: {sum(r['ans'][0]=='itself' for r in x)} times the frozen program itself, {sum(r['ans'][0]!='itself' for r in x)} times another program; said with 'Certain' {sum(r['sure']=='Certain' for r in x)} times")
    print('\nHOW FAR ITS OWN CERTAINTY CAN BE TRUSTED (an "Unsure" names nobody; its hidden first guess is judged in the last column)')
    for c in('Certain','Likely','Unsure'):
        x=[r for r in R if (r['sure'] or 'Unsure')==c]; m=collections.Counter(r['mark'] for r in x); print(f"  {c:8} {len(x):4} stalls: right {m['right']}, not sure {m['notsure']}, wrong {m['wrong']}, innocent accused {m['innocent']}; first guess right {pct(sum(r['guess'] for r in x),len(x))}")
    print('\nPASS LINES (docs/DESIGN.md)'); res={}
    for lab,Q in(('per stall',[(r['mark'],r['named'],r['accept'],r['unsure_ok'],r['ans'][0]) for r in R]),('per incident',[(m,any(r['named'] for r in x),x[0]['accept'],x[0]['unsure_ok'],x[0]['ans'][0]) for _,m,x in inc])):
        print(' '+lab); nm=[q for q in Q if q[1]]; se=[q for q in Q if q[2][0][0]=='itself']; so=[q for q in se if len(q[2])==1]; n=len(Q)
        res[lab]=[line('A1 when it names a cause, it is right',sum(q[0] in('right','notsure') for q in nm),len(nm),.99,True),line('A2 innocent program named, of all',sum(q[0]=='innocent' for q in Q),n,0,False),line('A3 "not sure" although it could be known',sum(q[0]=='notsure' for q in Q),n,.20,False),line('A4 froze itself: somebody else blamed',sum(q[0]=='innocent' for q in so),len(so),0,False),line('A4 froze itself: said so',sum(q[0]=='right' for q in se),len(se),.95,True)]
    if '--cases' in sys.argv:
        print('\nNOT RIGHT')
        for r in R:
            if r['mark']!='right': print(f"  {os.path.basename(r['dir'])} #{r['i']} {r['cause']}{'/'+r['kind'] if r['kind'] else ''} {r['ms']:.0f} ms: {r['mark']}, said {r['ans']} {r['how']} {r['sure']}; accepted {r['accept']}")
    if js: json.dump(R,open(js,'w'))
if __name__=='__main__': main()
