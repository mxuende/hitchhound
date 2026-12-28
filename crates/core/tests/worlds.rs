//! Random worlds with one planted cause each. The engine sees only the events; we compare with what we planted.
mod common;
mod sim;
use common::{check, name};
use lagcam_core::{explain_with_notes, model::*};
use sim::*;
use std::collections::BTreeMap;

/// Runs a fixed list of steps, then the last one forever.
fn list(mut steps: Vec<Op>) -> Brain {
    steps.reverse();
    Box::new(move |_, _, _| steps.pop().unwrap_or(Op::Exit))
}
/// Repeats a list of steps until `end`.
fn repeat(steps: Vec<Op>, end: Ns) -> Brain {
    let mut k = 0;
    Box::new(move |_, now, _| {
        if now >= end && k % steps.len() == 0 {
            return Op::Exit;
        }
        k += 1;
        steps[(k - 1) % steps.len()]
    })
}
/// Answers questions from queue `ch` one after the other. `during` is done for every question while `extra` lasts.
fn server(ch: usize, dev: u32, lock: Option<usize>, extra: (Ns, Ns, Vec<Op>)) -> Brain {
    let mut todo: Vec<Op> = vec![];
    Box::new(move |_, now, msg| {
        if let Some(m) = msg {
            if m.reply {
                todo.push(Op::Answer(m.from));
            }
            if let Some(l) = lock {
                todo.push(Op::Unlock(l));
                todo.push(Op::Lock(l));
            }
            if m.kb > 0 {
                todo.push(Op::Read { dev, kb: m.kb, n: 1 });
            }
            todo.push(Op::Cpu(m.cost));
            if now >= extra.0 && now < extra.1 {
                todo.extend(extra.2.iter().rev());
            }
        }
        todo.pop().unwrap_or(Op::Recv(ch))
    })
}

const CAUSES: [&str; 67] = [
    "high burst", "swarm of children", "hung window", "own window timer", "own sleeping worker", "tries again and again",
    "hog", "pinned hog", "disk flood", "lock asleep", "lock computing", "lock reading", "chain of locks", "long chain of locks", "flood with answers", "flood without answers",
    "flood that reads", "helper needs a lock", "slow helper", "sleepy helper", "own computing", "own sleep", "own reading", "own worker", "network", "network behind helper", "slow disk",
    "memory", "driver", "writes by a kernel worker", "starved lock holder", "helper asks a flooded helper", "pipe from a slow program",
    "own questions", "own questions at once", "own questions to a pool", "own questions to a resting helper", "own questions to a reading helper",
    "own questions through a helper", "own questions, a word on the way", "own questions, another thread asks", "every answer slow", "own huge order",
    "two locks", "poked, two locks", "poked, hung window", "poked, lock asleep", "poked, lock computing", "poked, own worker", "poked, chain of locks",
    "others ask 2 times as often", "others ask 5 times as often", "others ask 10 times as often", "others ask 90 times as often",
    "others ask 5 times as often, without answers", "others ask 90 times as often, without answers",
    "others ask 10 times as often, at once", "others ask 90 times as often, at once",
    "own questions, 2 times as many as others", "own questions, 5 times as many as others", "own questions, 10 times as many as others", "own questions, 90 times as many as others",
    "memory without a swap file", "own files, plenty of memory", "own files, nobody looked at the memory",
    "memory, swapped out before", "memory thrown out before, without a swap file",
];

struct Case {
    trace: Trace,
    victim: Tid,
    truth: String,
    stalls: Vec<(Ns, Ns)>,
    /// The recording does not show the reason: here "not sure" is the right answer.
    hidden: bool,
}

fn world(seed: u64, cause: &str) -> Case {
    let mut r = Rng(seed);
    // the frozen window is woken again and again while it waits: by the mouse, a shell, a program that watches it, the system
    let (poked, cause) = cause.strip_prefix("poked, ").map_or((false, cause), |c| (true, c));
    let cpus = r.pick(&[2usize, 4, 4, 6, 8]);
    let mut s = Sim::new(seed ^ 77, cpus);
    s.linux = r.chance(50);
    s.exact = !s.linux || r.chance(50);
    s.vague = !s.linux && !s.exact;
    s.hazy_sleep = !s.linux && r.chance(50);
    s.reasons = !s.linux && std::env::var("REASONS").map_or(seed / 7919 % 2 == 0, |x| x == "1");
    if s.reasons {
        s.answers = [Why::Reply, Why::Window, Why::Object][(seed / 7919 / 2 % 3) as usize];
    }
    if r.chance(60) { s.disk(r.range(2, 8) as usize, r.range(60, 400) * US, r.range(300, 2000)) } else { s.disk(1, r.range(2, 7) * MS, r.range(80, 200)) }
    let start = s.now;
    let t0 = start + r.range(1500, 2500) * MS;
    let d = r.range(300, 800) * MS;
    let end = t0 + d + 700 * MS;
    let (ask, ask2) = (s.chan(10), s.chan(16));
    let normal = 8;
    let kb = r.pick(&[16u32, 64, 128]);
    let cost = r.range(200, 1200) * US;

    // two helpers everybody uses; the first one asks the second for some of its work
    let svc = s.process("service.exe", false);
    let deep = s.process("deepservice.exe", false);
    let lock3 = (cause == "helper needs a lock").then_some(3);
    let extra = match cause {
        "slow helper" => (t0, t0 + d, vec![Op::Cpu(r.range(150, 400) * MS)]),
        "sleepy helper" => (t0, t0 + d, vec![Op::Sleep(r.range(150, 400) * MS)]),
        "network behind helper" => (t0, t0 + d, vec![Op::Net(r.range(150, 400) * MS)]),
        "helper asks a flooded helper" => (start, end, vec![Op::Send { to: ask2, cost, kb: 0, reply: true }, Op::Await]),
        _ => (0, 0, vec![]),
    };
    s.thread(svc, normal, start, server(ask, 0, lock3, extra));
    s.thread(deep, normal, start, server(ask2, 0, None, (0, 0, vec![])));

    // the program that will freeze: draws a picture every 16 ms and needs something else each time
    let app = s.process("app.exe", false);
    let own = s.chan(4);
    let worker_job = match cause {
        "own worker" => Op::Cpu(r.range(120, 400) * MS),
        "own sleeping worker" => Op::Sleep(r.range(120, 400) * MS),
        _ => Op::Cpu(500 * US),
    };
    s.thread(app, normal, start, server(own, 0, None, (t0, t0 + d, vec![worker_job])));
    // the window system: tells windows that their timers have run out
    let csrss = s.process("csrss.exe", false);
    let (clock, hung) = (s.chan(8), s.chan(8));
    s.thread(csrss, normal + 5, start, server(clock, 0, None, (0, end, vec![Op::Sleep(r.range(120, 400) * MS)])));
    let pipe = s.chan(4);
    // a helper nobody but this program uses; the program asks it for far too much
    let quiz = s.process("answers.exe", false);
    let (q1, q2) = (s.chan(400), s.chan(400));
    let each = r.pick(&[30 * US, 200 * US, MS, 5 * MS, 15 * MS]);
    let many = (r.range(200, 500) * MS / each).min(2500);
    let rest = match cause {
        "own questions to a resting helper" => vec![Op::Sleep(r.range(200, 2500) * US)],
        "own questions, a word on the way" => vec![Op::Send { to: q2, cost: 20 * US, kb: 0, reply: false }],
        _ => vec![],
    };
    let many = if cause == "own questions to a resting helper" { many.min(150) } else { many };
    match cause {
        "own questions to a pool" => {
            // one thread takes the questions, others answer them
            let who = std::rc::Rc::new(std::cell::RefCell::new(std::collections::VecDeque::<usize>::new()));
            let w = who.clone();
            s.thread(quiz, normal, start, Box::new(move |_, _, m| match m {
                Some(m) => {
                    w.borrow_mut().push_back(m.from);
                    Op::Send { to: q2, cost: m.cost, kb: 0, reply: false }
                }
                None => Op::Recv(q1),
            }));
            for _ in 0..r.range(1, 3) {
                let (w, mut done) = (who.clone(), false);
                s.thread(quiz, normal, start, Box::new(move |_, _, m| match m {
                    Some(m) => {
                        done = true;
                        Op::Cpu(m.cost)
                    }
                    None if std::mem::take(&mut done) => w.borrow_mut().pop_front().map_or(Op::Recv(q2), Op::Answer),
                    None => Op::Recv(q2),
                }));
            }
        }
        "own questions through a helper" => {
            let last = s.process("archive.exe", false);
            s.thread(quiz, normal, start, server(q1, 0, None, (0, u64::MAX, vec![Op::Send { to: q2, cost: each, kb: 0, reply: true }, Op::Await])));
            s.thread(last, normal, start, server(q2, 0, None, (0, 0, vec![])));
        }
        _ => {
            let when = if cause == "every answer slow" { (t0, t0 + d, vec![Op::Cpu(r.range(8, 40) * MS)]) } else { (0, u64::MAX, rest) };
            s.thread(quiz, normal, start, server(q1, 0, None, when));
            s.thread(quiz, normal, start, server(q2, 0, None, (0, 0, vec![])));
        }
    }
    // it shares the helper with somebody who asks more often or less often
    let times = cause.split(' ').find_map(|w| w.parse::<u64>().ok()).unwrap_or(0);
    let (many, each) = if cause.starts_with("others ask") {
        let n = r.range(5, 60);
        (n, (r.range(200, 500) * MS / n / (times + 1)).max(10 * US))
    } else {
        (many, each)
    };
    let kb_each = if cause == "own questions to a reading helper" { 64 } else { 0 };
    let cost_each = if cause == "own questions through a helper" { 20 * US } else { each };
    // sometimes it was asked before, now and then
    let known = r.chance(50);
    let slow = Rng(seed ^ 5).range(12, 40);
    let relay = s.chan(4);
    if cause == "own questions, another thread asks" {
        // the answers wake another thread of the program, and only that one tells the window
        s.thread(app, normal, start, {
            let (mut plan, mut to) = (Vec::<Op>::new(), None);
            Box::new(move |_, _, m| {
                if let Some(m) = m {
                    to = Some(m.from);
                    plan = (0..m.cost / US).flat_map(|_| [Op::Await, Op::Send { to: q1, cost: each, kb: 0, reply: true }]).collect();
                }
                plan.pop().or_else(|| to.take().map(Op::Answer)).unwrap_or(Op::Recv(relay))
            })
        });
    }
    let what = cause.to_string();
    let (mut n, mut plan, mut began) = (r.range(0, 5), Vec::<Op>::new(), 0);
    let mut hurt = 0u32;
    let victim = s.thread(app, normal, start, Box::new(move |r, now, _| {
        if let Some(op) = plan.pop() {
            return op;
        }
        if began > 0 {
            let used = now - began;
            began = 0;
            return Op::Sleep((16 * MS).saturating_sub(used).max(500 * US));
        }
        began = now;
        n += 1;
        plan = vec![Op::FrameEnd];
        let bad = now >= t0 && now < t0 + d;
        let special = match what.as_str() {
            "own computing" if bad => Some(vec![Op::Cpu(r.range(120, 400) * MS)]),
            "own sleep" if bad => Some(vec![Op::Sleep(r.range(120, 400) * MS)]),
            "own reading" if bad => Some((0..r.range(300, 700)).map(|_| Op::Read { dev: 0, kb: 1024, n: 1 }).collect()),
            "own worker" | "own sleeping worker" if bad => Some(vec![Op::Send { to: own, cost: MS, kb: 0, reply: true }, Op::Await]),
            "own window timer" if bad => Some(vec![Op::Send { to: clock, cost: 20 * US, kb: 0, reply: true }, Op::Await]),
            "two locks" if bad => Some(vec![Op::Lock(8), Op::Unlock(8), Op::Lock(9), Op::Unlock(9)]),
            "hung window" if bad => Some(vec![Op::Send { to: hung, cost: 50 * US, kb: 0, reply: true }, Op::Await]),
            "tries again and again" if bad => Some((0..40).flat_map(|_| [Op::Cpu(30 * US), Op::Sleep(10 * MS)]).collect()),
            "network" if bad => Some(vec![Op::Net(r.range(120, 400) * MS)]),
            "memory" | "memory, swapped out before" if bad => Some((0..900).map(|k| if k % 8 == 0 { Op::Cpu(200 * US) } else { Op::Fault { swap: k % 3 != 0 } }).collect()),
            "memory without a swap file" | "memory thrown out before, without a swap file" | "own files, plenty of memory" | "own files, nobody looked at the memory" if bad => Some((0..900).map(|k| if k % 8 == 0 { Op::Cpu(200 * US) } else { Op::Fault { swap: false } }).collect()),
            "driver" if bad && hurt < 1 => {
                hurt += 1;
                Some(vec![Op::DriverHere(r.range(120, 300) * MS), Op::Cpu(2 * MS)])
            }
            "pipe from a slow program" => Some(vec![Op::Recv(pipe)]),
            // it asks as often as always, but now every answer takes long
            "every answer slow" => Some((0..slow).flat_map(|_| [Op::Send { to: q1, cost: 200 * US, kb: 0, reply: true }, Op::Await, Op::Cpu(5 * US)]).collect()),
            // one question like all the others before, but for a hundred times as much
            "own huge order" => Some(vec![Op::Send { to: q1, cost: if bad { r.range(150, 400) * MS } else { cost_each.min(MS) }, kb: 0, reply: true }, Op::Await]),
            "own questions at once" if bad => {
                let n = many.min(390);
                Some((0..n).map(|_| Op::Send { to: q1, cost: cost_each, kb: 0, reply: true }).chain((0..n).flat_map(|_| [Op::Await, Op::Cpu(5 * US)])).collect())
            }
            "own questions, another thread asks" if bad => Some(vec![Op::Send { to: relay, cost: many * US, kb: 0, reply: true }, Op::Await]),
            w if (w.starts_with("own questions") || w.starts_with("others ask")) && bad => Some((0..many).flat_map(|_| [Op::Send { to: q1, cost: cost_each, kb: kb_each, reply: true }, Op::Await, Op::Cpu(5 * US)]).collect()),
            w if (w.starts_with("own questions") || w.starts_with("others ask")) && known && n % 5 == 0 => Some(vec![Op::Send { to: q1, cost: cost_each, kb: kb_each, reply: true }, Op::Await]),
            _ => None,
        };
        let step = special.unwrap_or_else(|| match n % 4 {
            0 => vec![Op::Read { dev: 0, kb, n: 1 }],
            1 => vec![Op::Lock(1), Op::Cpu(20 * US), Op::Unlock(1)],
            2 => vec![Op::Send { to: ask, cost, kb: 0, reply: true }, Op::Await],
            _ => vec![Op::Send { to: own, cost: 300 * US, kb: 0, reply: true }, Op::Await],
        });
        plan.extend(step.into_iter().rev());
        plan.push(Op::Cpu(r.range(1000, 4000) * US));
        Op::FrameStart
    }));

    if poked {
        let mouse = {
            s.trace.strings.push("mouclass.sys".into());
            Waker::Driver(s.trace.strings.len() as u32 - 1)
        };
        let (shell, watch) = (s.process("explorer.exe", false), s.process("watch.exe", false));
        let sys = s.process("System", true);
        let mut poker = |p: Pid, answer: bool, by: Option<Waker>, pause: Ns| {
            let mut k = 0;
            s.thread(p, normal, start, Box::new(move |r, now, _| {
                k += 1;
                match k % 3 {
                    _ if now >= end => Op::Exit,
                    1 => Op::Sleep(r.range(pause / 4, pause)),
                    2 => Op::Poke { to: victim, answer, by },
                    _ if answer => Op::Await,
                    _ => Op::Cpu(20 * US),
                }
            }));
        };
        if r.chance(80) { poker(sys, false, Some(mouse), 16 * MS) }
        if r.chance(60) { poker(shell, r.chance(50), None, r.range(20, 400) * MS) }
        if r.chance(60) { poker(watch, true, None, r.range(5, 60) * MS) }
        if r.chance(40) { poker(sys, r.chance(50), None, r.range(20, 200) * MS) }
    }

    // harmless programs doing a bit of everything
    let calm = ["music.exe", "mail.exe", "chat.exe", "notes.exe", "updater.exe", "indexer.exe", "backup.exe", "printer.exe", "sync.exe", "vpn.exe", "clock.exe", "weather.exe"];
    for name in &calm[..r.range(4, 12) as usize] {
        let p = s.process(name, false);
        let mut plan: Vec<Op> = vec![];
        let (load, uses1) = (r.range(200, 9000), r.chance(50));
        let mem = (cause.starts_with("memory") || cause.starts_with("own files")) && r.chance(60);
        let swap = cause == "memory" || cause == "memory, swapped out before";
        s.thread(p, normal - r.range(0, 1) as i16, start + r.range(0, 50) * MS, Box::new(move |r, now, _| {
            if let Some(op) = plan.pop() {
                return op;
            }
            plan.push(Op::Sleep(r.range(20, 150) * MS));
            if mem && now >= t0 && now < t0 + d {
                plan.extend((0..10).map(|_| Op::Fault { swap }));
            }
            match r.range(0, 9) {
                0..=2 => plan.push(Op::Read { dev: 0, kb: 64, n: 1 }),
                3 => plan.push(Op::Send { to: ask, cost: 500 * US, kb: 0, reply: false }),
                4 => plan.extend([Op::Await, Op::Send { to: ask, cost: 800 * US, kb: 0, reply: true }]),
                5 if uses1 => plan.extend([Op::Unlock(1), Op::Cpu(200 * US), Op::Lock(1)]),
                6 => plan.extend([Op::Await, Op::Send { to: ask2, cost: 500 * US, kb: 0, reply: true }]),
                7 => plan.push(Op::Net(r.range(5, 60) * MS)),
                _ => {}
            }
            Op::Cpu(r.range(100, load) * US)
        }));
    }
    // innocent but conspicuous: computes or reads all the time
    if r.chance(35) {
        let p = s.process("render.exe", false);
        for _ in 0..r.range(1, (cpus as u64 / 2).max(1)) {
            s.thread(p, normal - r.pick(&[1, 4]), start, repeat(vec![Op::Cpu(9 * MS), Op::Sleep(200 * US)], end));
        }
    }
    if r.chance(25) && s.disks[0].lanes > 1 {
        let p = s.process("stream.exe", false);
        s.thread(p, normal, start, repeat(vec![Op::Read { dev: 0, kb: 512, n: 1 }, Op::Sleep(12 * MS)], end));
    }

    // conspicuous at just the wrong moment: computes at low priority, reads a little, or holds a lock nobody needs
    if r.chance(60) {
        let p = s.process("decoy.exe", false);
        let at = t0 - r.range(0, 5) * MS;
        match r.range(0, 2) {
            0 => drop(s.thread(p, normal - 6, at, repeat(vec![Op::Cpu(5 * MS)], t0 + d))),
            1 => drop(s.thread(p, normal, at, repeat(vec![Op::Read { dev: 0, kb: 16, n: 1 }, Op::Sleep(6 * MS)], t0 + d))),
            _ => drop(s.thread(p, normal, at, list(vec![Op::Lock(7), Op::Sleep(d), Op::Unlock(7), Op::Send { to: ask, cost: 100 * US, kb: 0, reply: false }]))),
        }
    }

    // Every new thread is announced to csrss, as on Windows, and many a program tells a console how far it is.
    let (news, console) = (s.chan(50), s.chan(50));
    s.thread(csrss, normal + 5, start, server(news, 0, None, (0, 0, vec![])));
    let host = s.process("conhost.exe", false);
    s.thread(host, normal, start, server(console, 0, None, (0, 0, vec![])));
    let (announced, talks) = (r.chance(60), r.chance(30));
    let tells = move |mut steps: Vec<Op>, end: Ns| -> Brain {
        let hello = Op::Send { to: news, cost: 20 * US, kb: 0, reply: false };
        if talks {
            steps.extend([steps[0], steps[0], Op::Send { to: console, cost: 100 * US, kb: 0, reply: false }]);
        }
        let (mut first, mut rest) = (announced, repeat(steps, end));
        Box::new(move |r, now, m| if std::mem::take(&mut first) { hello } else { rest(r, now, m) })
    };

    if cause.contains("memory") && r.chance(70) {
        s.trace.strings.push(r.pick(&["C:\\Program Files\\App\\big.dll", "C:\\Program Files\\App\\data.bin"]).into());
        s.code = Some(s.trace.strings.len() as u32 - 1);
    }
    // the planted cause
    let bad = "culprit.exe";
    let p = s.process(bad, false);
    let one_process = r.chance(50);
    let more = |s: &mut Sim, k: u64| if one_process || k == 0 { p } else { s.process(bad, false) };
    let mut truth = bad;
    let jitter = |r: &mut Rng| r.range(0, 5) * MS;
    match cause {
        "hog" => {
            for k in 0..r.range(10 * cpus as u64, 20 * cpus as u64) {
                let pid = more(&mut s, k);
                s.thread(pid, normal + r.range(0, 4) as i16, t0 + jitter(&mut r), tells(vec![Op::Cpu(r.range(5, 40) * MS)], t0 + d));
            }
        }
        "high burst" => {
            for _ in 0..cpus {
                s.thread(p, normal + 6, t0 + jitter(&mut r), tells(vec![Op::Cpu(r.range(20, 60) * MS)], t0 + d));
            }
        }
        "swarm of children" => {
            // one program starts all of them; csrss has work with each
            let kid = if one_process { "child.exe" } else { bad };
            let bother = r.pick(&[0, 1, 5]) * MS;
            s.thread(p, normal + 1, t0, repeat(vec![Op::Cpu(2 * MS), Op::Sleep(20 * MS)], t0 + d));
            for k in 0..cpus as u64 * 40 {
                let pid = s.process(kid, false);
                s.trace.processes.get_mut(&pid).unwrap().parent = p;
                let hello = Op::Send { to: news, cost: bother, kb: 0, reply: false };
                s.thread(pid, normal + 1, t0 + (k / (3 * cpus as u64)) * 25 * MS + jitter(&mut r), list(vec![Op::Cpu(100 * US), hello, Op::Cpu(r.range(20, 40) * MS)]));
            }
        }
        "hung window" => {
            let job = if r.chance(50) { Op::Cpu(r.range(150, 500) * MS) } else { Op::Sleep(r.range(150, 500) * MS) };
            s.thread(p, normal, start, server(hung, 0, None, (t0, t0 + d, vec![job])));
        }
        "tries again and again" => {}
        "pinned hog" => {
            let c = r.range(0, cpus as u64 - 1) as usize;
            s.pin(victim, c);
            let h = s.thread(p, normal + 3, t0, tells(vec![Op::Cpu(20 * MS)], t0 + d));
            s.pin(h, c);
        }
        "disk flood" => {
            let slow = s.disks[0].lanes == 1;
            for k in 0..if slow { r.range(6, 30) } else { r.range(40, 120) } {
                let pid = more(&mut s, k);
                let op = Op::Read { dev: 0, kb: if slow { 1024 } else { 4096 }, n: 1 };
                s.thread(pid, normal, t0 + jitter(&mut r), repeat(vec![op, Op::Cpu(50 * US)], t0 + d));
            }
        }
        "lock asleep" => drop(s.thread(p, normal, t0, list(vec![Op::Lock(1), Op::Sleep(d), Op::Unlock(1)]))),
        "two locks" => {
            // one after the other, and nobody is woken in between; most of the time went to one of them
            let q = s.process("mail.exe", false);
            let (long, short) = (r.range(150, 500) * MS, r.range(10, 40) * MS);
            let (one, two, a, b) = if r.chance(50) { (p, q, long, long + short) } else { (q, p, short, long + short) };
            s.thread(one, normal, t0, list(vec![Op::Lock(8), Op::Sleep(a), Op::Unlock(8), Op::Sleep(end)]));
            s.thread(two, normal, t0, list(vec![Op::Lock(9), Op::Sleep(b), Op::Unlock(9), Op::Sleep(end)]));
        }
        "lock computing" => drop(s.thread(p, normal, t0, list(vec![Op::Lock(1), Op::Cpu(d), Op::Unlock(1)]))),
        "lock reading" => {
            let mut v = vec![Op::Lock(1)];
            v.extend((0..r.range(300, 600)).map(|_| Op::Read { dev: 0, kb: 1024, n: 1 }));
            v.push(Op::Unlock(1));
            s.thread(p, normal, t0, list(v));
        }
        "chain of locks" | "long chain of locks" => {
            let n = if cause == "chain of locks" { 1 } else { 3 };
            s.thread(p, normal, t0, list(vec![Op::Lock(4), Op::Sleep(d), Op::Unlock(4)]));
            // innocent ones in between: each holds one lock and waits for the next
            // (they end soon after, but not at once: that would mean that somebody ended them)
            let after = r.range(250, 1500) * MS;
            for k in 0..n {
                let q = s.process(["mail.exe", "chat.exe", "notes.exe"][k], false);
                let (mine, next) = (if k + 1 == n { 1 } else { 5 + k }, if k == 0 { 4 } else { 4 + k });
                s.thread(q, normal, t0 + (5 + 5 * k as u64) * MS, list(vec![Op::Lock(mine), Op::Cpu(100 * US), Op::Lock(next), Op::Cpu(100 * US), Op::Unlock(next), Op::Unlock(mine), Op::Sleep(after), Op::Cpu(MS)]));
            }
        }
        "flood with answers" => {
            let c = r.range(5, 20) * MS;
            for k in 0..r.range(8, 20) {
                let pid = more(&mut s, k);
                s.thread(pid, normal, t0 + jitter(&mut r), repeat(vec![Op::Cpu(30 * US), Op::Send { to: ask, cost: c, kb: 0, reply: true }, Op::Await], t0 + d));
            }
        }
        "flood without answers" => drop(s.thread(p, normal, t0, repeat(vec![Op::Cpu(20 * US), Op::Send { to: ask, cost: r.range(12, 30) * MS, kb: 0, reply: false }], t0 + d))),
        "flood that reads" => drop(s.thread(p, normal, t0, repeat(vec![Op::Cpu(20 * US), Op::Send { to: ask, cost: 300 * US, kb: 32768, reply: false }], t0 + d))),
        "helper asks a flooded helper" => drop(s.thread(p, normal, t0, repeat(vec![Op::Cpu(20 * US), Op::Send { to: ask2, cost: r.range(12, 30) * MS, kb: 0, reply: false }], t0 + d))),
        "helper needs a lock" => drop(s.thread(p, normal, t0, list(vec![Op::Lock(3), Op::Sleep(d), Op::Unlock(3)]))),
        "slow helper" | "sleepy helper" => truth = "service.exe",
        "own computing" | "own sleep" | "own reading" | "own worker" | "own sleeping worker" | "own window timer" | "own huge order" => truth = "itself",
        c if c.starts_with("others ask") => {
            let ask = Op::Send { to: q1, cost: each, kb: 0, reply: true };
            if c.ends_with("without answers") {
                // it just hands over one order after the other
                let tell = Op::Send { to: q1, cost: each, kb: 0, reply: false };
                let mut k = 0;
                s.thread(p, normal, t0, Box::new(move |_, now, _| {
                    k += 1;
                    // first a pile, then as many as are worked off
                    if now >= end { Op::Exit } else if k <= times || k % 2 == 0 { tell } else { Op::Sleep(each) }
                }));
            } else if c.ends_with("at once") {
                s.thread(p, normal, t0, repeat((0..times).map(|_| ask).chain((0..times).map(|_| Op::Await)).collect(), end));
            } else {
                for k in 0..times {
                    let pid = more(&mut s, k);
                    s.thread(pid, normal, t0 + jitter(&mut r), repeat(vec![ask, Op::Await, Op::Cpu(5 * US)], end));
                }
            }
        }
        c if c.starts_with("own questions") => {
            truth = "itself";
            if times > 0 {
                s.thread(p, normal, t0, repeat(vec![Op::Send { to: q1, cost: each, kb: 0, reply: true }, Op::Await, Op::Sleep(times * each)], end));
            }
        }
        "every answer slow" => truth = "answers.exe",
        "network" | "network behind helper" => truth = "network",
        "slow disk" => {
            s.disks[0].stuck = (t0, t0 + d);
            truth = "slow disk";
        }
        "memory" => truth = "memory",
        "memory without a swap file" => {
            s.trace.free = Some((40 << 20, 8 << 30));
            truth = "memory";
        }
        // it starts a moment before
        "own files, plenty of memory" => {
            s.trace.free = Some((3 << 30, 8 << 30));
            s.trace.started.insert(app, t0.saturating_sub(seed % 3000 * MS).max(1));
            truth = "itself";
        }
        // one that starts, or one that has been there for long
        "own files, nobody looked at the memory" => {
            if seed / 7919 % 2 == 0 {
                s.trace.started.insert(app, t0.saturating_sub(seed % 3000 * MS).max(1));
            }
            truth = "itself";
        }
        // The shortage is over, a lot is free again, and an old program has to fetch back what it lost.
        "memory, swapped out before" | "memory thrown out before, without a swap file" => {
            s.trace.free = Some((3 << 30, 8 << 30));
            if seed / 7919 % 2 == 0 {
                s.trace.started.insert(app, 0);
            }
            truth = "memory";
        }
        "driver" => truth = "driver nvlddmkm.sys",
        "writes by a kernel worker" => {
            let k = s.process("kworker/u8:3", true);
            let ch = s.chan(4);
            let n = if s.disks[0].lanes == 1 { 24 } else { 300 };
            s.thread(k, normal, start, Box::new(move |_, _, m| if m.is_some() { Op::Read { dev: 0, kb: 2048, n } } else { Op::Recv(ch) }));
            s.thread(p, normal, t0, repeat(vec![Op::Cpu(100 * US), Op::Send { to: ch, cost: 0, kb: 0, reply: false }], t0 + d));
        }
        "starved lock holder" => {
            let q = s.process("mail.exe", false);
            s.thread(q, 4, t0, list(vec![Op::Lock(1), Op::Cpu(15 * MS), Op::Unlock(1)]));
            for k in 0..3 * cpus as u64 {
                let pid = more(&mut s, k);
                s.thread(pid, 7, t0 + 2 * MS, tells(vec![Op::Cpu(30 * MS)], t0 + d));
            }
        }
        "pipe from a slow program" => {
            let mut k = 0;
            s.thread(p, normal, start, Box::new(move |_, now, _| {
                k += 1;
                match k % 2 {
                    0 => Op::Send { to: pipe, cost: 0, kb: 0, reply: false },
                    _ if now >= t0 && now < t0 + d => Op::Sleep(200 * MS),
                    _ => Op::Sleep(12 * MS),
                }
            }));
        }
        _ => unreachable!("{cause}"),
    }
    s.run(end);
    let stalls = s.frames.iter().copied().filter(|f| f.1 - f.0 > 100 * MS && f.1 > t0 && f.0 < t0 + d + 20 * MS).collect();
    let hidden = match cause {
        // it looks again and again whether something is there
        "tries again and again" => true,
        // a sleep that cannot be told from a wait with a time limit
        "own sleep" | "own sleeping worker" => s.hazy_sleep,
        // all questions at once: afterwards only wake-ups are seen, and those could be mere pokes
        "own questions at once" => true,
        // two waits one after the other, or one wait that was interrupted? Nothing in the recording tells
        "two locks" => true,
        "lock asleep" | "lock computing" | "chain of locks" if poked => true,
        // which hardware ended the wait is not in the recording
        "network" | "network behind helper" => !s.exact,
        // it works for long after our own question: a slow helper or a huge order?
        // a third of the work is a third of the time: that may well stay open
        c if times == 2 && c.contains("times as") => true,
        // pages of a library: thrown out before, or read for the first time?
        "own files, nobody looked at the memory" => !s.trace.started.contains_key(&app),
        "memory thrown out before, without a swap file" => true,
        // orders that find the helper busy and want no answer leave no trace at all
        c if c.starts_with("others") && c.ends_with("without answers") => true,
        "slow helper" | "hung window" | "sleepy helper" | "every answer slow" | "own huge order" => true,
        // dear questions or a slow helper? Earlier questions tell, but this program never asked one alone
        c if c.starts_with("own questions") => each >= 8 * MS && !known,
        _ => false,
    };
    Case { hidden, victim: s.tid(victim), truth: truth.into(), stalls, trace: s.trace }
}

#[derive(Default, Clone, Copy)]
struct Score {
    right: u32,
    innocent: u32,
    wrong: u32,
    unsure: u32,
    /// Not sure, and rightly so.
    doubt: u32,
    /// Counted under `unsure`: the program did without the disk for a second after its start, and then its own files came from the
    /// disk. That looks the same as pages that somebody took from it. (The measure stays as it was; this only says how many.)
    late: u32,
}

fn play(worlds: u64, seed: u64, only: Option<&str>, spoil: impl Fn(&mut Trace, &Stall, u64) -> bool) -> BTreeMap<&'static str, Score> {
    let mut all: BTreeMap<&str, Score> = BTreeMap::new();
    for cause in CAUSES.iter().filter(|c| only.map_or(true, |o| c.starts_with(o))) {
        for w in 0..worlds {
            let c = world(seed + w * 7919, cause);
            if std::env::var("SHOW").is_ok() && c.stalls.is_empty() {
                println!("no stall: {cause}, seed {}", seed + w * 7919);
            }
            for (k, (from, to)) in c.stalls.iter().enumerate() {
                let mut holed = None;
                let mut t = c.trace.clone();
                if spoil(&mut t, &Stall { victim: c.victim, from: *from, to: *to }, seed + w * 31 + k as u64) {
                    holed = Some(t);
                }
                let trace = holed.as_ref().unwrap_or(&c.trace);
                let clock = std::time::Instant::now();
                let (v, notes) = explain_with_notes(trace, &Stall { victim: c.victim, from: *from, to: *to }, 0);
                let v = check(&v);
                let took = clock.elapsed();
                assert!(took.as_secs() < 5, "{cause}, seed {}: {took:?} for {} events", seed + w * 7919, c.trace.events.len());
                if took.as_millis() > 200 && std::env::var("SHOW").is_ok() {
                    println!("slow: {cause}, seed {}: {took:?} for {} events", seed + w * 7919, c.trace.events.len());
                }
                let e = all.entry(cause).or_default();
                let got = name(&v.culprit);
                let result = if v.sure == Sure::Unsure && c.hidden {
                    e.doubt += 1;
                    "doubt"
                } else if v.sure == Sure::Unsure {
                    e.unsure += 1;
                    e.late += (cause.starts_with("own files") && c.trace.started.get(&c.victim).is_some_and(|t| t.saturating_add(1_000 * MS) < *from)) as u32;
                    "unsure"
                } else if got == c.truth || got == "child.exe" {
                    e.right += 1;
                    "right"
                } else if matches!(v.culprit, Culprit::Program { .. }) {
                    e.innocent += 1;
                    "INNOCENT"
                } else {
                    e.wrong += 1;
                    "wrong"
                };
                if !["right", "doubt"].contains(&result) && std::env::var("SHOW").is_ok() {
                    let s: Vec<String> = v.shares.iter().take(5).map(|s| format!("{} {}", name(&s.0), s.1 / MS)).collect();
                    println!("{result:8} {cause}, seed {}: wanted {}, got {got} {:?} {:?}, {} ms, {} | {:?}", seed + w * 7919, c.truth, v.how, v.sure, v.took / MS, s.join(", "), v.chain.iter().map(|l| &l.on).collect::<Vec<_>>());
                    println!("         {notes}");
                }
            }
        }
    }
    all
}

fn total(all: &BTreeMap<&str, Score>) -> Score {
    all.values().fold(Score::default(), |a, b| Score { right: a.right + b.right, innocent: a.innocent + b.innocent, wrong: a.wrong + b.wrong, unsure: a.unsure + b.unsure, doubt: a.doubt + b.doubt, late: a.late + b.late })
}
fn number(n: &str, or: u64) -> u64 {
    std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(or)
}
fn table(all: &BTreeMap<&str, Score>) {
    println!("{:30} right innocent wrong unsure  doubt  (unsure: own files long after the start)", "");
    for (k, s) in all {
        println!("{k:30} {:5} {:8} {:5} {:6} {:6} {:5}", s.right, s.innocent, s.wrong, s.unsure, s.doubt, s.late);
    }
    let t = total(all);
    println!("{:30} {:5} {:8} {:5} {:6} {:6} {:5}", "all", t.right, t.innocent, t.wrong, t.unsure, t.doubt, t.late);
}

/// The pass lines of docs/DESIGN.md, on our own invented worlds.
#[test]
fn planted_causes_are_found() {
    let only = std::env::var("ONLY").ok();
    let all = play(number("WORLDS", 6), number("SEED", 1), only.as_deref(), |_, _, _| false);
    table(&all);
    let t = total(&all);
    let n = (t.right + t.innocent + t.wrong + t.unsure) as f64;
    assert!(n > 0.0, "no stalls at all");
    let named = n - t.unsure as f64;
    assert_eq!(t.innocent, 0, "innocents accused");
    assert!(t.right as f64 >= 0.99 * named, "right too seldom");
    assert!(t.unsure as f64 <= 0.20 * n, "unsure too often");
    let own = all.iter().filter(|(k, _)| k.starts_with("own")).fold((0, 0), |a, (_, s)| (a.0 + s.right, a.1 + s.right + s.innocent + s.wrong + s.unsure));
    assert!(own.0 as f64 >= 0.95 * own.1 as f64, "a program that froze itself was not told so: {own:?}");
    for c in CAUSES.iter().filter(|c| only.as_deref().map_or(true, |o| c.starts_with(o))) {
        assert!(all.contains_key(c), "{c} never froze anything, so it was not tested");
    }
}

/// Every tenth event missing and the system says so: nobody may be accused with full certainty.
#[test]
fn holes_make_it_careful() {
    let only = std::env::var("ONLY").ok();
    let all = play(number("WORLDS", 2), number("SEED", 5), only.as_deref(), |t, _, _| {
        let mut r = Rng(9);
        let n = t.events.len();
        t.events.retain(|_| !r.chance(3));
        t.lost = (n - t.events.len()) as u64;
        true
    });
    table(&all);
    let t = total(&all);
    let n = (t.right + t.innocent + t.wrong + t.unsure) as f64;
    assert!(t.innocent as f64 <= 0.01 * n, "innocents accused");
}

/// The recording begins only shortly before the freeze: less is known about everybody, but nothing may become wrong.
#[test]
fn a_late_beginning_makes_nothing_wrong() {
    let only = std::env::var("ONLY").ok();
    let all = play(number("WORLDS", 1), number("SEED", 11), only.as_deref(), |t, stall, seed| {
        let begin = stall.from.saturating_sub(Rng(seed).range(0, 400) * MS);
        t.events.retain(|e| e.t >= begin);
        true
    });
    table(&all);
    let t = total(&all);
    assert_eq!((t.innocent, t.wrong), (0, 0));
}

/// Everything is missing for a moment during the freeze, and the system says how much.
#[test]
fn a_gap_that_was_told_makes_nothing_wrong() {
    let only = std::env::var("ONLY").ok();
    let all = play(number("WORLDS", 1), number("SEED", 17), only.as_deref(), |t, stall, seed| {
        let (from, to) = (stall.from, stall.to);
        let mut r = Rng(seed);
        let at = from.saturating_sub(20 * MS) + r.range(0, (to - from + 40 * MS) / 1000) * 1000;
        let long = r.pick(&[20, 200, 2_000, 30_000]) * US;
        let n = t.events.len();
        t.events.retain(|e| e.t < at || e.t >= at + long);
        t.lost = (n - t.events.len()) as u64;
        true
    });
    table(&all);
    let t = total(&all);
    assert_eq!((t.innocent, t.wrong), (0, 0));
}

/// Stacks for every wait of the frozen thread. `kind` 0: true ones, in its own code. 1: somebody else's file is in the way of
/// every wait that has a cause of its own. 2: from other moments, and refused files of other times and threads.
fn closer_look(t: &mut Trace, stall: &Stall, seed: u64, kind: u8) -> bool {
    let Stall { victim, from, to } = *stall;
    let mut text = |s: &str| {
        t.strings.push(s.into());
        t.strings.len() as Str - 1
    };
    let (sleep, wait, none) = (text("NtDelayExecution"), text("NtWaitForSingleObject"), text(""));
    let (ntdll, base, shell) = (text("C:\\Windows\\System32\\ntdll.dll"), text("C:\\Windows\\System32\\KernelBase.dll"), text("C:\\Windows\\System32\\shell32.dll"));
    let (app, other) = (text("C:\\App\\app.exe"), text("C:\\Keys\\keys.dll"));
    let part = |file, part_of| Module { file, part_of };
    let own = vec![part(ntdll, PartOf::Windows), part(base, PartOf::Windows), part(app, PartOf::TheProgram), part(ntdll, PartOf::Windows)];
    let add_on = vec![part(ntdll, PartOf::Windows), part(base, PartOf::Windows), part(other, PartOf::Others), part(shell, PartOf::Windows), part(app, PartOf::TheProgram)];
    let mut r = Rng(seed ^ 3);
    let (mut by, mut out) = (None, vec![]);
    for e in &t.events {
        match e.kind {
            Kind::Wake { target, by: b } if target == victim => by = Some(b),
            Kind::Switch { next, .. } if next == victim && e.t > from => {
                let by = by.take();
                let clock = by == Some(Waker::Timer);
                let modules = if kind == 0 || kind == 1 && !matches!(by, Some(Waker::Thread(_) | Waker::Driver(_))) { own.clone() } else { add_on.clone() };
                let t = if kind == 2 { from + r.range(0, to - from) } else { e.t };
                out.push(Stack { t, tid: victim, call: if clock { sleep } else { wait }, modules, complete: true });
            }
            _ => {}
        }
    }
    if kind == 2 {
        let d = to - from;
        let holder = t.processes.iter().filter(|p| p.1.name != "app.exe").map(|p| *p.0).max().unwrap_or(0);
        for (a, b, tid) in [(from.saturating_sub(2 * d), from.saturating_sub(d), victim), (from, from + d / 4, victim), (from, to, victim ^ 1), (to + d, to + 2 * d, victim)] {
            t.refused.push(Refused { tid, from: a, to: b, file: none, holder });
        }
    }
    out.sort_by_key(|s| s.t);
    t.stacks = out;
    true
}

#[test]
fn a_closer_look_makes_nothing_wrong() {
    let only = std::env::var("ONLY").ok();
    for kind in 0..3 {
        let all = play(number("WORLDS", 1), number("SEED", 23), only.as_deref(), |t, stall, seed| closer_look(t, stall, seed, kind));
        println!("kind {kind}");
        table(&all);
        let t = total(&all);
        assert_eq!((t.innocent, t.wrong), (0, 0), "kind {kind}");
    }
}
