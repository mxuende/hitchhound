//! Weeks of use in an hour: load comes and goes, now and then something freezes. What the program uses may not grow.
use super::os::*;
use super::stage::*;
use std::time::{Duration, Instant};

/// One round of the load takes this many minutes; only whole rounds are compared.
const ROUND: usize = 5;
const LOADS: [&str; ROUND] = ["quiet", "load", "crowd", "programs", "storm"];

struct Minute {
    u: Use,
    cpu_ms: u64,
    files: usize,
    recording_kb: u64,
}

/// `how`: "watch" the test command, "tray" the installed program without its limits, "home" exactly as a user has it.
/// `every`: at most one freeze in so many seconds, 0 = one after the other.
pub fn run(lagcam: &str, how: &str, minutes: usize, every: u64) -> bool {
    urgent();
    no_privileges();
    let mut r = Report { passed: 0, failed: 0, started: Instant::now() };
    let mut s = Stage::new(lagcam);
    s.sweep();
    let home = how == "home";
    s.no_limit = !home;
    let mut w = match s.program(if home { "tray" } else { how }, &[]) {
        Ok(w) => w,
        Err(e) => {
            r.check("soak", false, e);
            return false;
        }
    };
    let mut v = s.victim("victim.exe");
    v.grow_up();
    v.front();
    let mut sum = Sum::default();
    let mut all: Vec<Minute> = vec![];
    let mut before = usage(w.p.pid).unwrap_or_default();
    let causes = ["sleep", "held", "hog", "spin", "held-spin"];
    let mut unsure = causes.map(|c| (c, 0));
    let mut n = 0;
    println!("minute load private_kb working_kb handles gdi user threads cpu_ms files recording_kb lost");
    for m in 0..minutes {
        let end = Instant::now() + Duration::from_secs(60);
        let load = LOADS[m % ROUND];
        let p = match load {
            "load" => Player::start(&s.actor("load.exe"), &["act", "load", "50000"]).ok(),
            "crowd" => Player::start(&s.actor("crowd.exe"), &["act", "crowd", "1500", "50000"]).ok(),
            "storm" => Player::start(&s.actor("storm.exe"), &["act", "storm", "20000"]).ok(),
            _ => None,
        };
        while Instant::now() + Duration::from_secs(14) < end {
            if load == "programs" {
                for _ in 0..40 {
                    if let Ok(mut x) = Player::start(&s.actor("short.exe"), &["act", "nothing"]) {
                        x.ended(2000);
                    }
                }
            }
            let (c, begun) = (causes[n % causes.len()], Instant::now());
            n += 1;
            let t = s.freeze(&mut v, c, 600, &format!("culprit{}.exe", n % 7), 2000);
            let old = sum.unsure;
            w.said(&t, 6000, &mut sum, &format!("minute {m} {load} {c}"));
            unsure[(n - 1) % causes.len()].1 += sum.unsure - old;
            sleep(6000);
            let rest = (begun + Duration::from_secs(every)).min(end);
            sleep(rest.saturating_duration_since(Instant::now()).as_millis() as u64);
        }
        drop(p);
        sleep(end.saturating_duration_since(Instant::now()).as_millis() as u64);
        let Some(u) = usage(w.p.pid) else {
            println!("the program is gone, exit code {:?}", w.p.ended(0));
            break;
        };
        let rec = sessions().into_iter().filter(|x| ours(&x.name)).fold((0, 0), |a, x| (a.0 + x.kb as u64, a.1 + x.lost));
        let x = Minute { u, cpu_ms: u.cpu_ms.saturating_sub(before.cpu_ms), files: leftovers().len(), recording_kb: rec.0 };
        println!("{m} {load} {} {} {} {} {} {} {} {} {} {}", u.private_kb, u.working_kb, u.handles, u.gdi, u.user, u.threads, x.cpu_ms, x.files, x.recording_kb, rec.1);
        before = u;
        all.push(x);
    }
    r.check("soak-alive", w.alive() && all.len() == minutes, format!("minutes={}", all.len()));
    r.check("soak-never-wrong", sum.wrong == 0 && sum.missed == 0 && (sum.answered() + sum.left) as usize >= n * 9 / 10 && sum.answered() as usize >= if home { minutes / 4 } else { n * 9 / 10 }, format!("freezes={n} {}", sum.text()));
    // The second round against the last one: by then everything has been used once. In a run of hours, hours are compared.
    let round = if minutes >= 180 { 60 } else { ROUND };
    let rounds = all.len() / round;
    let hours: Vec<u64> = all.chunks(60).map(|h| h.iter().map(|m| m.u.private_kb).sum::<u64>() / h.len() as u64).collect();
    println!("private memory, average of every hour in KB: {hours:?}");
    println!("not sure, by cause: {unsure:?} of {}", n / causes.len());
    if rounds < 3 {
        r.check("soak-long-enough", false, format!("{rounds} rounds"));
        return false;
    }
    let mean = |k: usize, f: &dyn Fn(&Minute) -> u64| all[k * round..(k + 1) * round].iter().map(f).sum::<u64>() as f64 / round as f64;
    let mut same = |name: &str, f: &dyn Fn(&Minute) -> u64, extra: f64, part: f64| {
        let (a, b) = (mean(1, f), mean(rounds - 1, f));
        let most = a * (1.0 + part) + extra;
        r.check(&format!("soak-{name}"), b <= most, format!("start={a:.1} end={b:.1} allowed={most:.1}"));
    };
    same("private-kb", &|m| m.u.private_kb, 300.0, 0.1);
    // What Windows keeps for us after we gave it back may swing; what we really use may not grow. The program writes one
    // line after every look. Here in KB, averages of equal parts of the run.
    let own: Vec<(Vec<u64>, Vec<u64>)> = w.lines().iter().filter(|l| l.contains("\"own memory\"")).map(|l| (list(l, "kb"), list(l, "after"))).collect();
    let part = |n: usize, k: usize, f: &dyn Fn(&(Vec<u64>, Vec<u64>)) -> u64| {
        let of = &own[own.len() * k / n..own.len() * (k + 1) / n];
        of.iter().map(f).sum::<u64>() / (of.len() as u64).max(1)
    };
    println!("own memory in 30 equal parts of the run, all/held/in use (after giving back):");
    for row in 0..3 {
        println!("  {}", (row * 10..row * 10 + 10).map(|k| format!("{}/{}/{} ({}/{}/{})", part(30, k, &|x| at(&x.0, 0)), part(30, k, &|x| at(&x.0, 1)), part(30, k, &|x| at(&x.0, 2)), part(30, k, &|x| at(&x.1, 0)), part(30, k, &|x| at(&x.1, 1)), part(30, k, &|x| at(&x.1, 2)))).collect::<Vec<_>>().join(" "));
    }
    let (a, b) = (part(rounds, 1, &|x| at(&x.0, 2)), part(rounds, rounds - 1, &|x| at(&x.0, 2)));
    r.check("soak-memory-in-use", own.len() * 2 >= sum.answered() as usize && a > 0 && b <= a * 11 / 10, format!("lines={} of {} looks start={a} end={b} allowed={}", own.len(), sum.answered(), a * 11 / 10));
    let mut same = |name: &str, f: &dyn Fn(&Minute) -> u64, extra: f64, part: f64| {
        let (a, b) = (mean(1, f), mean(rounds - 1, f));
        let most = a * (1.0 + part) + extra;
        r.check(&format!("soak-{name}"), b <= most, format!("start={a:.1} end={b:.1} allowed={most:.1}"));
    };
    same("handles", &|m| m.u.handles as u64, 4.0, 0.0);
    same("windows-objects", &|m| (m.u.gdi + m.u.user) as u64, 4.0, 0.0);
    same("threads", &|m| m.u.threads as u64, 1.0, 0.0);
    same("cpu-ms-per-minute", &|m| m.cpu_ms, 60.0, 0.25);
    same("files", &|m| m.files as u64, 0.5, 0.0);
    same("recording-kb", &|m| m.recording_kb, 0.0, 0.0);
    let code = w.quit();
    let left = s.left();
    r.check("soak-clean-end", code == Some(0) && left.is_empty(), format!("exit={code:?} left=[{left}]"));
    println!("SOAK {how}: {} passed, {} failed", r.passed, r.failed);
    r.failed == 0
}

/// The numbers of `"name":[1,2,3]`.
fn list(line: &str, name: &str) -> Vec<u64> {
    let Some((_, rest)) = line.split_once(&format!("\"{name}\":[")) else { return vec![] };
    rest.split(']').next().unwrap_or("").split(',').filter_map(|x| x.trim().parse().ok()).collect()
}

fn at(v: &[u64], i: usize) -> u64 {
    v.get(i).copied().unwrap_or(0)
}
