use lagcam_core::model::*;
use std::collections::HashMap;
fn main() {
    for p in std::env::args().skip(1) {
        let b = std::fs::read(&p).unwrap();
        let t = lagcam_etl::read(&b).unwrap();
        println!("== {p}");
        let mut on: HashMap<Tid, u16> = HashMap::new();
        let mut early: HashMap<Tid, u64> = HashMap::new();
        let mut lag: Vec<u64> = vec![];
        let mut offs: HashMap<String, u64> = HashMap::new();
        let mut woke: HashMap<Tid, u64> = HashMap::new();
        let mut delay: Vec<u64> = vec![];
        let mut off_at: HashMap<Tid, (u64, Off, bool)> = HashMap::new();
        let mut nowake: HashMap<String, (u64, u64)> = HashMap::new();
        let mut wakeby: HashMap<String, u64> = HashMap::new();
        for e in &t.events {
            match e.kind {
                Kind::Switch { cpu, prev, next, off, .. } => {
                    if let Some(w) = early.remove(&prev) {
                        lag.push(e.t - w);
                        *offs.entry(format!("{off:?}")).or_default() += 1;
                    }
                    if let Some(w) = woke.remove(&next) { delay.push(e.t - w); }
                    if let Some((_, o, w)) = off_at.remove(&next) {
                        let x = nowake.entry(format!("{o:?}")).or_default();
                        x.0 += 1; x.1 += !w as u64;
                    }
                    on.remove(&prev);
                    if prev != 0 { off_at.insert(prev, (e.t, off, false)); }
                    on.insert(next, cpu);
                }
                Kind::Wake { target, by } => {
                    if on.contains_key(&target) { early.insert(target, e.t); }
                    woke.insert(target, e.t);
                    if let Some(x) = off_at.get_mut(&target) { x.2 = true;
                        *wakeby.entry(format!("{:?} {}", x.1, match by { Waker::Thread(_) => "thread", Waker::Interrupt => "irq", _ => "?" })).or_default() += 1; }
                }
                _ => {}
            }
        }
        lag.sort(); delay.sort();
        let q = |v: &Vec<u64>| -> Vec<u64> { [0, 50, 90, 99, 100].iter().map(|p| v.get((v.len().max(1) - 1) * p / 100).copied().unwrap_or(0) / 1000).collect() };
        println!("early wakes {} lag us {:?} {offs:?}", lag.len(), q(&lag));
        println!("wake->run {} us {:?}", delay.len(), q(&delay));
        println!("ran again after (n, without a wake): {nowake:?}");
        println!("wakes by {wakeby:?}");
        let s = lagcam_etl::summary(&b).unwrap(); println!("skipped {}", s.skipped_bytes);
    }
}
