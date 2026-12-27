//! `explain`: from a recording and a list of stalls to one JSON line per stall.
use crate::build::Names;
use crate::json::{parse, q, J};
use lagcam_core::model::*;
use std::path::Path;

pub fn run(trace: &str, stalls: &str, procs: Option<&str>) -> Result<String, String> {
    let read = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    // thread-to-process list: given, or lying next to the recording
    let beside = [format!("{trace}.procs.json"), Path::new(trace).with_file_name("procs.json").to_string_lossy().into_owned()];
    let procs = procs.map(str::to_string).or_else(|| beside.into_iter().find(|p| Path::new(p).is_file()));
    let given = match &procs {
        Some(p) => {
            eprintln!("note: program names from {p}");
            Some(parse(&String::from_utf8_lossy(&read(p)?)).ok_or_else(|| format!("{p}: not valid JSON"))?)
        }
        None => None,
    };
    let (mut tr, complete, bad) = crate::load_with(&read(trace)?, |n| if let Some(j) = &given { side(j, n) });
    if bad > 0 {
        eprintln!("note: {bad} lines not understood");
    }
    let stalls = parse_stalls(&String::from_utf8_lossy(&read(stalls)?)).ok_or_else(|| format!("{stalls}: expected [{{\"tid\":1,\"from\":1.5,\"to\":1.9}}]"))?;
    let lost = tr.lost;
    let mut out = String::new();
    for (i, s) in stalls.iter().enumerate() {
        // a stall that began before the recording was whole has a hole in its story
        tr.lost = lost + u64::from(s.from < complete);
        out.push_str(&line(i, &lagcam_core::explain(&tr, s)));
        out.push('\n');
    }
    Ok(out)
}

pub fn side(j: &J, n: &mut Names) {
    let J::Obj(m) = j else { return };
    for (tid, v) in m {
        let Ok(tid) = tid.trim().parse::<Tid>() else { continue };
        let pid = v.get("pid").and_then(J::num).map_or(tid, |p| p as Pid);
        n.tgid.insert(tid, pid);
        if let Some(name) = v.get("name").and_then(J::str) {
            n.process.entry(pid).or_default().name = name.into();
        }
    }
}

pub fn parse_stalls(s: &str) -> Option<Vec<Stall>> {
    let J::Arr(a) = parse(s)? else { return None };
    let ns = |x: &J, k: &str| Some((x.get(k)?.num().filter(|v| *v >= 0.0)? * 1e9).round() as Ns);
    a.iter().map(|x| Some(Stall { victim: x.get("tid")?.num()? as Tid, from: ns(x, "from")?, to: ns(x, "to")? })).collect()
}

pub fn parts(c: &Culprit) -> (&'static str, String) {
    match c {
        Culprit::Program { name, .. } => ("program", name.clone()),
        Culprit::Itself => ("itself", String::new()),
        Culprit::AddOn { module } => ("addon", module.clone()),
        Culprit::Driver { module } => ("driver", module.clone()),
        Culprit::SlowDisk { dev } => ("slowdisk", format!("{}:{}", dev >> 20, dev & 0xfffff)),
        Culprit::Memory { biggest } => ("memory", biggest.clone().unwrap_or_default()),
        Culprit::Network => ("network", String::new()),
        Culprit::System => ("system", String::new()),
        Culprit::Unknown => ("unknown", String::new()),
    }
}

pub fn line(i: usize, v: &Verdict) -> String {
    let ms = |n: Ns| format!("{:.1}", n as f64 / 1e6);
    let (kind, name) = parts(&v.culprit);
    let pid = if let Culprit::Program { pid, .. } = v.culprit { format!("\"pid\":{pid},") } else { String::new() };
    let chain: Vec<String> = v.chain.iter().map(|l| format!("{{\"who\":{},\"on\":{},\"how\":\"{:?}\",\"took_ms\":{}}}", q(&l.who), q(&l.on), l.how, ms(l.took))).collect();
    let shares: Vec<String> = v.shares.iter().map(|(c, t)| { let (k, n) = parts(c); format!("{{\"culprit\":\"{k}\",\"name\":{},\"ms\":{}}}", q(&n), ms(*t)) }).collect();
    format!(
        "{{\"stall\":{i},\"culprit\":\"{kind}\",\"name\":{},{pid}\"how\":\"{:?}\",\"sure\":\"{:?}\",\"chain\":[{}],\"shares\":[{}],\"took_ms\":{}}}",
        q(&name), v.how, v.sure, chain.join(","), shares.join(","), ms(v.took)
    )
}
