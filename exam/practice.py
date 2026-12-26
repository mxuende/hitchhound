"""Practice world: public, with the truth. Four planted causes with random program names, many innocent programs around them.
  python3 practice.py SEED SECONDS OUTDIR          record one world (run under the exclusive quiet.lock, as root)
  python3 practice.py SEED SECONDS OUTDIR clean    same world without the troublemakers: there must be no stalls
Writes OUTDIR/rec.txt (kernel events as text), stalls.json, procs.json, truth.json.
truth.json: stalls[i] belongs to stalls.json[i]; "accept" lists every answer that counts as right."""
import os,sys,json,random,time,subprocess,shutil,re
HERE=os.path.dirname(os.path.abspath(__file__)); BIG=os.environ.get('LAGCAM_BIG','/tmp/claude-0/s/913234992903/scratchpad/practice/big.dat'); now=lambda: time.clock_gettime(time.CLOCK_MONOTONIC)
TR='/sys/kernel/tracing/instances/lagcam_practice'
EV='sched/sched_switch sched/sched_waking block/block_bio_queue block/block_rq_issue block/block_rq_complete task/task_newtask sched/sched_process_exec exceptions/page_fault_user raw_syscalls/sys_enter raw_syscalls/sys_exit irq/irq_handler_entry irq/irq_handler_exit irq/softirq_entry irq/softirq_exit net/netif_rx'.split()
NAMES='wechat qqmusic thunder netdisk cloudsync updater indexer antivirus printer browser player launcher mailer notes screenrec vpnhelper backup photos torrent calendar weather clipboard inputime gamebar'.split()
def tw(f,v): open(f'{TR}/{f}','w').write(str(v))
def record_start():
    os.makedirs(TR,exist_ok=True); tw('tracing_on',0); tw('trace_clock','mono'); tw('options/record-tgid',1); tw('buffer_size_kb',60000); tw('trace','')
    for e in ('sys_enter','sys_exit'): tw(f'events/raw_syscalls/{e}/filter','id != 228') # the actors' own look at their processor time
    for e in EV: tw(f'events/{e}/enable',1)
    tw('tracing_on',1)
def record_stop(out):
    tw('tracing_on',0)
    with open(TR+'/trace','rb') as a, open(out,'wb') as b: shutil.copyfileobj(a,b,1<<22)
    lost=sum(int(re.search(r'overrun: (\d+)',open(f'{TR}/per_cpu/{c}/stats').read())[1]) for c in os.listdir(TR+'/per_cpu')); tw('set_event',''); tw('trace',''); os.rmdir(TR); return lost
def main(seed,dur,out,clean):
    r=random.Random(seed); names=NAMES[:]; r.shuffle(names); W=out+'/w'; shutil.rmtree(W,ignore_errors=True); os.makedirs(W); exe=W+'/.actor'; subprocess.check_call(['gcc','-O2','-w','-o',exe,HERE+'/actor.c','-lpthread'])
    os.makedirs(os.path.dirname(BIG),exist_ok=True)
    if not os.path.exists(BIG):
        with open(BIG,'wb') as f: [f.write(os.urandom(1<<20)) for _ in range(512)]
        os.sync()
    open(W+'/shared.lock','w').close(); sock=f'helper{seed}.{os.getpid()}'; lock=W+'/shared.lock'; P=[]
    jobs=['burn:3','burn:8',f'disk:{BIG}:64:1',f'svc:{sock}:600',f'flock:{lock}:500']
    if not clean: record_start()
    T0=now()+1.5; END=T0+dur
    def start(name,role,*a): os.path.exists(f'{W}/{name}') or os.link(exe,f'{W}/{name}'); P.append(subprocess.Popen([f'{W}/{name}',role,f'end={END:.4f}',*a])); return P[-1].pid
    start(names.pop(),'service',f'sock={sock}'); vic=start('app','victim',f'ops=disk:{BIG}:64:2,flock:{lock}:200,svc:{sock}:600',f'out={out}/frames.txt')
    for _ in range(10): start(names.pop(),'noise','ops='+','.join(r.sample(jobs,3)))
    t=1.0; plan=[]; kinds=[]
    while True:
        d=r.uniform(.35,.7)
        if t+d>dur-1: break
        kinds=kinds or r.sample(['hog','disk','lock','flood'],4); k=kinds.pop(); n=r.choice(names)+f'_{len(plan)}'; a=[f't={T0+t:.4f}',f'd={d:.3f}','life='+','.join(r.sample(jobs,2))]
        if not clean: start(n,dict(hog='hog',disk='flooddisk',lock='hold',flood='floodsvc')[k],*a,*dict(hog=[f'n={r.choice([10,40])}'],disk=[f'file={BIG}',f'n={r.choice([90,140])}'],lock=[f'file={lock}'],flood=[f'sock={sock}',f'work={r.choice([8000,20000])}'])[k])
        plan.append(dict(cause=k,name=n,t=T0+t,d=d)); t+=d+r.uniform(.8,1.3)
    time.sleep(max(0,END-now()+.2)); procs={}
    for p in filter(str.isdigit,os.listdir('/proc')):
        try:
            try: nm=os.path.basename(os.readlink(f'/proc/{p}/exe'))
            except OSError: nm=open(f'/proc/{p}/comm').read().strip()
            for x in os.listdir(f'/proc/{p}/task'): procs[x]=dict(pid=int(p),name=nm)
        except OSError: pass
    lost=0 if clean else record_stop(out+'/rec.txt')
    P[1].wait()
    for p in P: p.kill(); p.wait()
    st=[]; tr=[]
    for l in open(out+'/frames.txt'):
        a,b,op=l.split(); a=float(a); b=float(b)
        if b-a<=.1: continue
        h=[x for x in plan if a<x['t']+x['d']+(.9 if x['cause']=='flood' else .12) and b>x['t']]; st.append({'tid':vic,'from':a,'to':b}); tr.append(dict(cause=h[0]['cause'],accept=[['program',h[0]['name']]],inc=f"{seed}.{plan.index(h[0])}",op=op,ms=round((b-a)*1000)) if len(h)==1 else dict(cause='unplanned',accept=[],op=op,ms=round((b-a)*1000)))
    shutil.rmtree(W); json.dump(st,open(out+'/stalls.json','w')); json.dump(procs,open(out+'/procs.json','w')); json.dump(dict(seed=seed,victim='app',stalls=tr,planted=[dict(id=f'{seed}.{i}',cause=x['cause']) for i,x in enumerate(plan)]),open(out+'/truth.json','w'))
    print(out,'clean' if clean else '','stalls over 100 ms:',len(st),{k:sum(x['cause']==k for x in tr) for k in ('hog','disk','lock','flood','unplanned')},'lost events',lost)
if __name__=='__main__': os.makedirs(sys.argv[3],exist_ok=True); main(int(sys.argv[1]),float(sys.argv[2]),sys.argv[3].rstrip('/'),sys.argv[4:]==['clean'])
